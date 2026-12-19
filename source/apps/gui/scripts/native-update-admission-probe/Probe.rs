use khor_gui_core::updates::UpdateBlocker;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{Listener, Manager, WebviewUrl, WebviewWindowBuilder};
#[path = "@MAIN_WINDOW@"]
mod main_window;
#[path = "@ADMISSION@"]
mod update_admission;
use update_admission::UpdateAdmission;

#[derive(Default)]
struct Probe {
    admission: Arc<UpdateAdmission>,
    loaded: Mutex<BTreeSet<String>>,
    events: Mutex<Vec<serde_json::Value>>,
    event_loop_turns: AtomicU64,
    windows: Mutex<serde_json::Value>,
    stage: Mutex<(String, String)>,
    silent: Mutex<BTreeSet<String>>,
    received: Mutex<BTreeMap<String, usize>>,
    errors: Mutex<Vec<String>>,
}

impl Probe {
    fn stage(&self, phase: &str, window: &str) {
        *self.stage.lock().unwrap() = (phase.to_owned(), window.to_owned());
        eprintln!("stage={phase} window={window}");
    }
    fn event(&self, value: serde_json::Value) {
        eprintln!("{value}");
        let mut events = self.events.lock().unwrap();
        if events.len() < 512 {
            events.push(value);
        }
    }
}

fn failure_report(state: &Probe, error: String) -> serde_json::Value {
    let (stage, window) = state.stage.lock().unwrap().clone();
    serde_json::json!({"passed":false,"stage":stage,"window":window,"error":error,
        "loaded":state.loaded.lock().unwrap().clone(),"received":state.received.lock().unwrap().clone(),
        "checkpoint_errors":state.errors.lock().unwrap().clone(),
        "events":state.events.lock().unwrap().clone(),"windows":state.windows.lock().unwrap().clone(),
        "event_loop_turns":state.event_loop_turns.load(Ordering::Relaxed)})
}

async fn snapshot(app: &tauri::AppHandle) -> serde_json::Value {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    if let Err(error)=app.run_on_main_thread(move || {
        let views=handle.webviews();
        let windows:Vec<_>=handle.windows().into_iter().map(|(label,window)| {
            let children:Vec<_>=views.values().filter(|view| view.window().label()==label).map(|view|view.label().to_owned()).collect();
            let size=window.inner_size().ok().map(|size|[size.width,size.height]);
            serde_json::json!({"label":label,"visible":window.is_visible().ok(),"size":size,"webviews":children})
        }).collect();
        let _=tx.send(serde_json::json!(windows));
    }) {return serde_json::json!({"snapshot_error":error.to_string()});}
    match tokio::time::timeout(Duration::from_secs(2), rx).await {
        Ok(Ok(windows)) => windows,
        other => serde_json::json!({"snapshot_error":format!("main-thread snapshot: {other:?}")}),
    }
}

// Wry discards eval callbacks while initial scripts are still queued. The
// real Finished hook runs after did_commit_navigation cleared that queue.
async fn wait_for_initial_loads(state: &Probe) -> Result<(), String> {
    const WINDOWS: [&str; 4] = ["main", "settings", "page:browser", "code:editor"];
    state.stage("first-page-load", "main,settings,page:browser,code:editor");
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if WINDOWS
                .iter()
                .all(|label| state.loaded.lock().unwrap().contains(*label))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(|_| {
        let loaded = state.loaded.lock().unwrap();
        let missing: Vec<_> = WINDOWS
            .into_iter()
            .filter(|label| !loaded.contains(*label))
            .collect();
        format!(
            "first-page-load: no Finished event from {}",
            missing.join(",")
        )
    })
}

fn checkpoint(view: tauri::Webview, probe: Arc<Probe>) {
    let label = view.label().to_owned();
    let evaluate = view.clone();
    view.listen("app-update:prepare", move |event| {
        *probe
            .received
            .lock()
            .unwrap()
            .entry(label.clone())
            .or_default() += 1;
        if probe.silent.lock().unwrap().contains(&label) {
            return;
        }
        let nonce = match serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|value| value["nonce"].as_str().map(str::to_owned))
        {
            Some(nonce) => nonce,
            None => {
                probe
                    .errors
                    .lock()
                    .unwrap()
                    .push(format!("checkpoint/{label}: invalid prepare payload"));
                return;
            }
        };
        let state = probe.clone();
        let owner = label.clone();
        let error_state = probe.clone();
        if let Err(error) =
            evaluate.eval_with_callback("window.__probeBlockers || []", move |json| {
                match serde_json::from_str::<Vec<UpdateBlocker>>(&json) {
                    Ok(blockers) => {
                        if let Err(error) = state.admission.reply(&owner, &nonce, blockers) {
                            state
                                .errors
                                .lock()
                                .unwrap()
                                .push(format!("checkpoint/{owner}: {error}"));
                        }
                    }
                    Err(error) => state
                        .errors
                        .lock()
                        .unwrap()
                        .push(format!("WK checkpoint {owner}: {error}: {json}")),
                }
            })
        {
            error_state
                .errors
                .lock()
                .unwrap()
                .push(format!("checkpoint/{label}: eval dispatch: {error}"));
        }
    });
}

async fn js(app: &tauri::AppHandle, label: &str, script: &str) -> Result<String, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = Mutex::new(Some(tx));
    app.get_webview(label)
        .ok_or(format!("missing real webview {label}"))?
        .eval_with_callback(script.to_owned(), move |value| {
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(value);
            }
        })
        .map_err(|e| format!("eval/{label}: dispatch: {e}"))?;
    tokio::time::timeout(Duration::from_secs(10), rx)
        .await
        .map_err(|e| format!("eval/{label}: callback timeout: {e}"))?
        .map_err(|e| format!("eval/{label}: callback channel closed: {e}"))
}
fn check(value: bool, reason: &str) -> Result<(), String> {
    if value { Ok(()) } else { Err(reason.into()) }
}
async fn probe(app: tauri::AppHandle, state: Arc<Probe>) -> Result<serde_json::Value, String> {
    state.stage("native-membership", "main");
    // Real Wry/WK windows exist before the test starts; this invariant proves
    // the exact Tauri API distinction behind the production regression.
    check(app.windows().contains_key("main"), "native main absent")?;
    check(
        !app.webview_windows().contains_key("main"),
        "main did not become multi-webview",
    )?;
    let windows = snapshot(&app).await;
    *state.windows.lock().unwrap() = windows;
    wait_for_initial_loads(&state).await?;
    for label in ["main", "settings", "page:browser", "code:editor"] {
        state.stage("document-ready-state", label);
        let mut ready = false;
        for _ in 0..100 {
            if js(&app, label, "document.readyState").await? == "\"complete\"" {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        check(
            ready,
            &format!("document-ready-state/{label}: actual WK document did not become ready"),
        )?;
        check(
            js(&app, label, "document.body.dataset.updateAdmissionProbe").await? == "\"ready\"",
            &format!("document-ready-state/{label}: served probe document marker missing"),
        )?;
    }
    state.stage("settings-open", "main");
    let settings_events = Arc::new(Mutex::new(0usize));
    let events = settings_events.clone();
    let main = app.get_webview("main").unwrap();
    let listener = main.listen("settings:open", move |_| *events.lock().unwrap() += 1);
    main_window::show_settings_for(&app, Some("about".into()), None).map_err(|e| e.to_string())?;
    check(
        *settings_events.lock().unwrap() == 1,
        "settings did not reach the multi-webview main",
    )?;
    main.unlisten(listener);
    state.stage("editor-blocker", "code:editor");
    let editor = match state.admission.prepare(&app, false).await {
        Err(failure) => failure,
        Ok(_) => return Err("unclosed editor admitted restart".into()),
    };
    check(
        editor.detail.contains("code:editor"),
        "editor diagnosis lost label",
    )?;
    check(
        app.get_window("code:editor").is_some(),
        "preparation closed the editor",
    )?;
    check(
        state.received.lock().unwrap().is_empty(),
        "editor rejection checkpointed prematurely",
    )?;
    state.stage("close-editor", "code:editor");
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let result = handle
            .get_window("code:editor")
            .unwrap()
            .close()
            .map_err(|e| e.to_string());
        let _ = tx.send(result);
    })
    .map_err(|e| e.to_string())?;
    rx.await
        .map_err(|e| format!("close-editor/code:editor: {e}"))??;
    // Membership removal is asynchronous even though close was dispatched.
    for _ in 0..100 {
        if app.get_window("code:editor").is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    state.stage("unsaved-blocker", "main");
    js(
        &app,
        "main",
        "window.__probeBlockers=['unsaved-files']; true",
    )
    .await?;
    let blocked = match state.admission.prepare(&app, false).await {
        Err(failure) => failure,
        Ok(_) => return Err("multi-webview main's unsaved content was omitted".into()),
    };
    check(
        blocked.blocked.contains(&UpdateBlocker::UnsavedFiles),
        "main blocker missing",
    )?;
    check(
        blocked
            .detail
            .contains(khor_catalog::gui::update_window_main()),
        "main blocker lost window name",
    )?;
    js(&app, "main", "window.__probeBlockers=[]; true").await?;
    state.stage("silent-window-timeout", "settings");
    state.silent.lock().unwrap().insert("settings".into());
    let started = std::time::Instant::now();
    let timed = match state.admission.prepare(&app, false).await {
        Err(failure) => failure,
        Ok(_) => return Err("silent legacy settings window admitted restart".into()),
    };
    check(
        started.elapsed() >= Duration::from_secs(5),
        "production timeout was shortened",
    )?;
    check(
        timed
            .detail
            .contains(khor_catalog::gui::update_window_settings()),
        "timeout lost settings window",
    )?;
    check(
        !timed
            .detail
            .contains(khor_catalog::gui::update_window_main()),
        "ready main falsely diagnosed as timeout",
    )?;
    state.silent.lock().unwrap().clear();
    // Unchanged production admission must release failed preparations and a
    // successful permit; two retries exercise both release paths.
    for retry in 0..2 {
        state.stage(
            if retry == 0 {
                "retry-after-failure"
            } else {
                "retry-after-permit-drop"
            },
            "main,settings",
        );
        let permit = state
            .admission
            .prepare(&app, false)
            .await
            .map_err(|failure| failure.detail)?;
        drop(permit);
    }
    state.stage("checkpoint-bridge", "main,settings");
    check(
        state.errors.lock().unwrap().is_empty(),
        "real WK/Tauri checkpoint bridge error",
    )?;
    let received = state.received.lock().unwrap().clone();
    check(
        received.get("main").copied().unwrap_or(0) >= 4,
        "main never checkpointed",
    )?;
    check(
        received.get("settings").copied().unwrap_or(0) >= 4,
        "legacy settings never checkpointed",
    )?;
    Ok(
        serde_json::json!({"passed":true,"real_runtime":"Tauri/Wry/WKWebView","received":received,"checks":["main owns browser child","settings opens on native main","editor explicit close","main unsaved blocker","legacy settings timeout","failed preparation retry","permit drop retry"]}),
    )
}
fn main() {
    let out = std::env::args().nth(1).expect("report path");
    let mut context = tauri::test::mock_context(tauri::test::noop_assets());
    context.config_mut().identifier = "io.khor.update-admission-probe".into();
    let state = Arc::new(Probe::default());
    let page_loads = state.clone();
    let protocol = state.clone();
    let termination = state.clone();
    let loop_events = state.clone();
    let final_state = state.clone();
    let final_out = out.clone();
    let panic_state = state.clone();
    let panic_out = out.clone();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let stage = panic_state
            .stage
            .try_lock()
            .map(|stage| stage.clone())
            .unwrap_or(("panic".into(), "stage lock unavailable".into()));
        let report = serde_json::json!({"passed":false,"stage":stage.0,"window":stage.1,"panic":info.to_string(),"pid":std::process::id()});
        let _ = std::fs::write(&panic_out, serde_json::to_vec_pretty(&report).unwrap());
        eprintln!("{report}");
        previous_hook(info);
    }));
    let boot_error_state = state.clone();
    let boot_error_out = out.clone();
    let app = tauri::Builder::default()
        .register_uri_scheme_protocol("khor-update-probe", move |context,request| {
            protocol.event(serde_json::json!({"kind":"protocol-request","window":context.webview_label(),"url":request.uri().to_string()}));
            tauri::http::Response::builder().header("Content-Type","text/html; charset=utf-8")
                .body(b"<!doctype html><meta charset=utf-8><title>Isolated native admission</title><body data-update-admission-probe=ready>Disposable native update checkpoint</body>".to_vec()).unwrap()
        })
        .on_web_content_process_terminate(move |view| {
            termination.event(serde_json::json!({"kind":"webkit-content-process-terminated","window":view.label(),"reason":"Tauri exposes no native termination reason code"}));
            termination.errors.lock().unwrap().push(format!("webkit process terminated: {}",view.label()));
        })
        .on_page_load(move |view, payload| {
            page_loads.event(serde_json::json!({"kind":"page-load","window":view.label(),"event":format!("{:?}",payload.event()),"url":payload.url().to_string()}));
            if payload.event() == tauri::webview::PageLoadEvent::Finished {
                page_loads
                    .loaded
                    .lock()
                    .unwrap()
                    .insert(view.label().to_owned());
            }
        })
        .setup(move |app| {
            // Tauri-runtime-wry skips with_url entirely for about:blank, so
            // that sentinel never starts navigation or clears pending scripts.
            let url = |page:&str| WebviewUrl::CustomProtocol(format!("khor-update-probe://localhost/{page}").parse().unwrap());
            state.stage("create-window", "main");
            WebviewWindowBuilder::new(app, "main", url("main"))
                .title("Isolated update admission")
                .inner_size(700., 500.)
                .build()?;
            state.stage("create-child", "page:browser");
            app.get_window("main").unwrap().add_child(
                tauri::webview::WebviewBuilder::new("page:browser", url("browser")),
                tauri::LogicalPosition::new(350., 0.),
                tauri::LogicalSize::new(300., 300.),
            )?;
            state.stage("create-window", "settings");
            WebviewWindowBuilder::new(app, "settings", url("settings"))
                .title("Legacy isolated settings")
                .build()?;
            state.stage("create-window", "code:editor");
            WebviewWindowBuilder::new(app, "code:editor", url("editor"))
                .title("Disposable unclosed editor")
                .build()?;
            for label in ["main", "settings"] {
                checkpoint(app.get_webview(label).unwrap(), state.clone());
            }
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let result = probe(handle.clone(), state.clone()).await;
                let passed = result.is_ok();
                if !passed {
                    let windows=snapshot(&handle).await;
                    *state.windows.lock().unwrap()=windows;
                }
                let report = result.unwrap_or_else(|error| failure_report(&state, error));
                std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
                println!("{report}");
                handle.exit(if passed { 0 } else { 1 });
            });
            Ok(())
        })
        .build(context)
        .unwrap_or_else(|error| {
            let report = failure_report(&boot_error_state, error.to_string());
            std::fs::write(&boot_error_out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
            eprintln!("{report}");
            std::process::exit(1);
        });
    let code = app.run_return(move |_, event| match event {
        tauri::RunEvent::MainEventsCleared => {
            loop_events.event_loop_turns.fetch_add(1, Ordering::Relaxed);
        }
        tauri::RunEvent::Ready => loop_events
            .event(serde_json::json!({"kind":"event-loop-ready","pid":std::process::id()})),
        tauri::RunEvent::Resumed => {
            loop_events.event(serde_json::json!({"kind":"event-loop-resumed"}))
        }
        tauri::RunEvent::ExitRequested { code, .. } => {
            loop_events.event(serde_json::json!({"kind":"exit-requested","code":code}))
        }
        tauri::RunEvent::Exit => loop_events.event(serde_json::json!({"kind":"event-loop-exit"})),
        tauri::RunEvent::WindowEvent { label, event, .. } => loop_events.event(
            serde_json::json!({"kind":"window-event","window":label,"event":format!("{event:?}")}),
        ),
        _ => {}
    });
    let mut report = std::fs::read(&final_out)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .unwrap_or_else(|| {
            failure_report(
                &final_state,
                "event loop returned without a completed probe report".into(),
            )
        });
    report["process_exit_code"] = code.into();
    report["pid"] = std::process::id().into();
    report["events"] = serde_json::json!(final_state.events.lock().unwrap().clone());
    report["event_loop_turns"] = final_state.event_loop_turns.load(Ordering::Relaxed).into();
    std::fs::write(&final_out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    std::process::exit(if code == 0 && report["passed"] != true {
        1
    } else {
        code
    });
}
