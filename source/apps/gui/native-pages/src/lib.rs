//! Rust side of the Android native page adapter (C2).
//!
//! A page is an ordinary Android `WebView` owned by `KhorPagesPlugin`, laid
//! over Tauri's main WebView. This crate only carries validated operations and
//! never gives the external page Tauri's JavaScript bridge: the plugin's
//! `load(webView)` stores the host container, and pages are fresh WebViews.
//!
//! The single-exit broker in the frontend closes pages and drops borrows
//! before calling here with a different proxy. Rust still refuses a mismatched
//! proxy so a race cannot silently move a page to another exit.

#[cfg(target_os = "android")]
use std::collections::HashMap;
#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(target_os = "android")]
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "android")]
use khor_gui_core::web::{PageNavigationError, PageNavigationPhase, PageNavigationState};
#[cfg(target_os = "android")]
use tauri::Manager;

#[cfg(target_os = "android")]
struct Pages<R: tauri::Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "android")]
type EventSink = Box<dyn Fn(&str, serde_json::Value) + Send + Sync + 'static>;

/// The Tauri app handle captured at plugin setup; Kotlin's WebView callbacks
/// enter through `nativePageEvent` (JNI) and leave through `emit_to("main")`.
#[cfg(target_os = "android")]
static EVENT_SINK: OnceLock<Mutex<EventSink>> = OnceLock::new();

pub fn init<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("khor-pages")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let handle = _api.register_android_plugin("cloud.khor.pages", "KhorPagesPlugin")?;
                _app.manage(Pages(handle));
                let events = _app.clone();
                let _ = EVENT_SINK.set(Mutex::new(Box::new(
                    move |event: &str, payload: serde_json::Value| {
                        use tauri::Emitter;
                        let _ = events.emit_to("main", event, payload);
                    },
                )));
            }
            Ok(())
        })
        .build()
}

#[cfg(target_os = "android")]
fn emit(event: &str, payload: serde_json::Value) {
    if let Some(sink) = EVENT_SINK.get()
        && let Ok(sink) = sink.lock()
    {
        sink(event, payload);
    }
}

#[cfg(target_os = "android")]
fn word(tab: &str, event: &str, text: &str) {
    emit(event, serde_json::json!({ "tab": tab, "text": text }));
}

/// Per-tab navigation snapshots. `view` increases when a new native view is
/// made, `navigation` on each new load, `revision` on every published state.
/// Frontend `loading-rule` accepts only decimal ids and terminal states are
/// sticky for the same navigation (so fail then finish stays failed).
#[cfg(target_os = "android")]
#[derive(Clone)]
struct TabNav {
    view: u64,
    navigation: u64,
    revision: u64,
    phase: PageNavigationPhase,
    estimate: Option<f64>,
    requested_url: String,
    url: String,
    exit: String,
    proxied: bool,
    error: Option<PageNavigationError>,
}

#[cfg(target_os = "android")]
fn navs() -> &'static Mutex<HashMap<String, TabNav>> {
    static NAVS: OnceLock<Mutex<HashMap<String, TabNav>>> = OnceLock::new();
    NAVS.get_or_init(Default::default)
}

/// View/navigation/revision ids are decimal and must stay strictly new across
/// close+reopen of the same tab: the frontend keeps its last accepted snapshot
/// and ignores a lower revision even after a native view was destroyed.
#[cfg(target_os = "android")]
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(target_os = "android")]
fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[cfg(target_os = "android")]
fn snapshot(tab: &str, nav: &TabNav) -> PageNavigationState {
    PageNavigationState {
        tab: tab.to_owned(),
        view: nav.view.to_string(),
        navigation: nav.navigation.to_string(),
        revision: nav.revision.to_string(),
        phase: nav.phase.clone(),
        estimate: nav.estimate,
        requested_url: nav.requested_url.clone(),
        url: nav.url.clone(),
        exit: nav.exit.clone(),
        proxied: nav.proxied,
        error: nav.error.clone(),
    }
}

#[cfg(target_os = "android")]
fn publish(tab: &str, nav: &TabNav) {
    emit(
        "page:navigation",
        serde_json::to_value(snapshot(tab, nav)).unwrap_or(serde_json::Value::Null),
    );
}

#[cfg(target_os = "android")]
fn nav_open(tab: &str, url: &str, exit: &str, proxied: bool) {
    let published = {
        let Ok(mut map) = navs().lock() else {
            return;
        };
        if let Some(nav) = map.get_mut(tab) {
            nav.exit = exit.to_owned();
            nav.proxied = proxied;
            if nav.url == url {
                // Reuse/resume of the same page: keep its latest phase.
                None
            } else {
                nav.requested_url = url.to_owned();
                nav.url = url.to_owned();
                nav.navigation = next_id();
                nav.revision = next_id();
                nav.phase = PageNavigationPhase::Opening;
                nav.estimate = None;
                nav.error = None;
                Some(snapshot(tab, nav))
            }
        } else {
            let nav = TabNav {
                view: next_id(),
                navigation: next_id(),
                revision: next_id(),
                phase: PageNavigationPhase::Opening,
                estimate: None,
                requested_url: url.to_owned(),
                url: url.to_owned(),
                exit: exit.to_owned(),
                proxied,
                error: None,
            };
            let snap = snapshot(tab, &nav);
            map.insert(tab.to_owned(), nav);
            Some(snap)
        }
    };
    if let Some(state) = published {
        emit(
            "page:navigation",
            serde_json::to_value(state).unwrap_or(serde_json::Value::Null),
        );
    }
}

#[cfg(target_os = "android")]
fn nav_forget(tab: &str) {
    if let Ok(mut map) = navs().lock() {
        map.remove(tab);
    }
}

#[cfg(target_os = "android")]
fn nav_event(tab: &str, kind: &str, text: &str) {
    let published = {
        let Ok(mut map) = navs().lock() else {
            return;
        };
        let Some(nav) = map.get_mut(tab) else {
            return;
        };
        match kind {
            "begin" => {
                if nav.phase != PageNavigationPhase::Opening {
                    nav.navigation = next_id();
                }
                nav.phase = PageNavigationPhase::Started;
                nav.estimate = None;
                nav.error = None;
                if !text.is_empty() {
                    nav.url = text.to_owned();
                }
            }
            "commit" => {
                if matches!(
                    nav.phase,
                    PageNavigationPhase::Failed
                        | PageNavigationPhase::Cancelled
                        | PageNavigationPhase::Finished
                ) {
                    return;
                }
                nav.phase = PageNavigationPhase::Committed;
                nav.estimate = None;
                nav.error = None;
                if !text.is_empty() {
                    nav.url = text.to_owned();
                }
            }
            "finish" => {
                if matches!(
                    nav.phase,
                    PageNavigationPhase::Failed | PageNavigationPhase::Cancelled
                ) {
                    return;
                }
                nav.phase = PageNavigationPhase::Finished;
                nav.estimate = Some(1.0);
                nav.error = None;
                if !text.is_empty() {
                    nav.url = text.to_owned();
                }
            }
            "fail" => {
                let parsed: serde_json::Value =
                    serde_json::from_str(text).unwrap_or(serde_json::Value::Null);
                let url = parsed
                    .get("url")
                    .and_then(serde_json::Value::as_str)
                    .filter(|url| !url.is_empty())
                    .unwrap_or(&nav.url)
                    .to_owned();
                let code = match parsed.get("code") {
                    Some(serde_json::Value::String(code)) => code.clone(),
                    Some(code) => code.to_string(),
                    None => "unknown".to_owned(),
                };
                let description = parsed
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("page load failed")
                    .to_owned();
                nav.phase = PageNavigationPhase::Failed;
                nav.estimate = None;
                nav.url = url.clone();
                nav.error = Some(PageNavigationError {
                    domain: "android.webkit.WebViewClient".to_owned(),
                    code,
                    description,
                    url,
                    underlying: Vec::new(),
                    truncated: false,
                });
            }
            "cancel" => {
                nav.phase = PageNavigationPhase::Cancelled;
                nav.estimate = None;
            }
            _ => return,
        }
        nav.revision = next_id();
        snapshot(tab, nav)
    };
    emit(
        "page:navigation",
        serde_json::to_value(published).unwrap_or(serde_json::Value::Null),
    );
}

/// Current navigation snapshot for one tab (what `page_state` answers).
#[cfg(target_os = "android")]
pub fn state(tab: &str) -> Option<PageNavigationState> {
    let map = navs().lock().ok()?;
    map.get(tab).map(|nav| snapshot(tab, nav))
}

/// Chromium's own error document may fire title/went/steps after a main-frame
/// failure or a stop. Those are not the page's identity; keep the last good
/// URL/title while the navigation state carries the failure.
#[cfg(target_os = "android")]
fn words_allowed(tab: &str) -> bool {
    navs()
        .lock()
        .ok()
        .and_then(|map| {
            map.get(tab).map(|nav| {
                !matches!(
                    nav.phase,
                    PageNavigationPhase::Failed | PageNavigationPhase::Cancelled
                )
            })
        })
        .unwrap_or(true)
}

/// Kotlin's `private external fun nativePageEvent(tab, kind, text)` lands
/// here. Only live page WebViews call it; the payload is addressed to the
/// main face, never broadcast to the external page.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_cloud_khor_pages_KhorPagesPlugin_nativePageEvent(
    mut env: jni::JNIEnv,
    _this: jni::objects::JObject,
    tab: jni::objects::JString,
    kind: jni::objects::JString,
    text: jni::objects::JString,
) {
    let Ok(tab) = env.get_string(&tab).map(String::from) else {
        return;
    };
    let Ok(kind) = env.get_string(&kind).map(String::from) else {
        return;
    };
    let Ok(text) = env.get_string(&text).map(String::from) else {
        return;
    };
    match kind.as_str() {
        "title" if words_allowed(&tab) => word(&tab, "page:title", &text),
        "went" if words_allowed(&tab) => word(&tab, "page:went", &text),
        "steps" if words_allowed(&tab) => word(&tab, "page:steps", &text),
        "begin" | "commit" | "finish" | "fail" | "cancel" => nav_event(&tab, &kind, &text),
        _ => {}
    }
}

/// Opens (or re-opens) one tab's page over the main WebView. `proxy` is
/// `Some("host:port")` for a borrowed exit and `None` for direct.
/// `exit` is the machine name (empty for direct) for the navigation snapshot.
/// Bounds are CSS pixels from the face; Kotlin converts with display density.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
pub async fn open<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tab: &str,
    url: &str,
    proxy: Option<&str>,
    agent: Option<&str>,
    shim: Option<&str>,
    exit: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    nav_open(tab, url, exit, proxy.is_some());
    let result = app
        .state::<Pages<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>(
            "openPage",
            serde_json::json!({
                "tab": tab,
                "url": url,
                "proxy": proxy,
                "agent": agent,
                "shim": shim,
                "x": x,
                "y": y,
                "w": w,
                "h": h,
            }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string());
    if result.is_err() {
        nav_forget(tab);
    }
    result
}

#[cfg(target_os = "android")]
pub fn move_page<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tab: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    app.state::<Pages<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>(
            "movePage",
            serde_json::json!({"tab": tab, "x": x, "y": y, "w": w, "h": h}),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub fn hide_page<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tab: &str) -> Result<(), String> {
    app.state::<Pages<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>("hidePage", serde_json::json!({"tab": tab}))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub fn show_page<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tab: &str) -> Result<(), String> {
    app.state::<Pages<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>("showPage", serde_json::json!({"tab": tab}))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub fn close_page<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tab: &str) -> Result<(), String> {
    let result = app
        .state::<Pages<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>("closePage", serde_json::json!({"tab": tab}))
        .map(|_| ())
        .map_err(|e| e.to_string());
    if result.is_ok() {
        nav_forget(tab);
    }
    result
}

/// Whether this tab has a live page and its own back/forward history flags.
/// `None` means no page exists for the tab (not "both false").
#[cfg(target_os = "android")]
pub struct Steps {
    pub back: bool,
    pub forward: bool,
}

#[cfg(target_os = "android")]
pub async fn steps<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tab: &str,
) -> Result<Option<Steps>, String> {
    let value = app
        .state::<Pages<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>("pageSteps", serde_json::json!({"tab": tab}))
        .await
        .map_err(|e| e.to_string())?;
    if value.get("present").and_then(serde_json::Value::as_bool) != Some(true) {
        return Ok(None);
    }
    Ok(Some(Steps {
        back: value
            .get("back")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        forward: value
            .get("forward")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
    }))
}

#[cfg(target_os = "android")]
pub fn step<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tab: &str,
    way: &str,
) -> Result<(), String> {
    app.state::<Pages<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>(
            "pageStep",
            serde_json::json!({"tab": tab, "way": way}),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
}
