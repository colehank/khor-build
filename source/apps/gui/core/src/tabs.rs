//! The browsing tabs, shaped for the screen (docs/SHELL.md 第 2 条).
//!
//! **A rename and nothing else.** What a tab *is*, where the list
//! lives, which one is in front after a close, and who may mint an id
//! are all decided in `khor_node::tabs`; this layer gives the fields TS
//! names and decides nothing — the same line `workspaces` draws, and
//! the same one 「CLI 与 GUI 等价」 asks for: `khor tabs` and this
//! module call the identical functions, so there is no second answer
//! for the two to disagree about.
//!
//! # Why the face does not keep its own copy any more
//!
//! It did, in `localStorage`, and everything worked except the part of
//! the ruling that says the terminal has to be able to list, open and
//! close them. A list only the webview can read is a list nothing else
//! can check or repair.

use std::path::Path;

use khor_node::tabs;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One open tab.
///
/// **`title` is stored, not derived**, and that is what lets a restart
/// draw the whole column before a single page has been asked for
/// (第 2 条:「页面内容可以在点到那枚时才加载」).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TabRow {
    pub id: String,
    /// The exit machine's device id, empty on a tab pointed nowhere.
    pub device: String,
    pub url: String,
    pub title: String,
    /// Put at the top by a person; sorts above every unpinned tab and
    /// cannot be closed until it is unpinned (`khor_node::tabs::pin`).
    pub pinned: bool,
    /// The session it was opened from, empty where none is known
    /// (`khor_node::tabs::Tab::session`, UX-37 §1). Optional on the way
    /// in: a face that predates it sends rows without it, and the node
    /// keeps the file's.
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub view: Option<String>,
    /// Identifies an acknowledged opening operation, including blank tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request: Option<String>,
    /// When a person last put it in front or pointed it somewhere, ms
    /// since the epoch, 0 when never (`khor_node::tabs::Tab::touched`):
    /// the row's 「how long ago it was opened」 (UX-48). Read only on the
    /// way out; `save_all` keeps the file's.
    #[serde(default)]
    #[ts(type = "number")]
    pub touched: u64,
}

/// One kind's tabs and which is in front. `active` is empty only when
/// there are no tabs at all (`khor_node::tabs::Open::settle`).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TabsOpen {
    pub tabs: Vec<TabRow>,
    pub active: String,
}

fn shape(open: tabs::Open) -> TabsOpen {
    TabsOpen {
        tabs: open
            .tabs
            .into_iter()
            .map(|t| TabRow {
                id: t.id,
                device: t.device,
                url: t.url,
                title: t.title,
                pinned: t.pinned,
                session: t.session,
                view: t.view,
                request: (!t.request.is_empty()).then_some(t.request),
                touched: t.touched,
            })
            .collect(),
        active: open.active,
    }
}

pub fn list(root: &Path, kind: &str) -> TabsOpen {
    // The retired 「置顶的网页 / 置顶的目录」 rows become sidebar pins the
    // first time this process looks at the tabs (`Node::migrate_place_pins`,
    // once per row, so a later process moves only what has arrived since).
    // Once per process rather than per call: the column polls this.
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| {
        if let Ok(n) = khor_node::Node::open(root.to_path_buf()) {
            let _ = n.migrate_place_pins();
        }
    });
    local_list(root, kind)
}

/// The screen's cache needs no device identity, including before Node startup.
pub(crate) fn local_list(root: &Path, kind: &str) -> TabsOpen {
    shape(tabs::list(root, kind))
}

static LOCAL_IO: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static LOCAL_WAITING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

/// Keep the original tab-file lock, atomic save and acknowledgement. Once a
/// write starts it keeps its physical seat until it returns, even if the
/// window leaves. A cancelled queued request never starts a later write.
pub(crate) async fn local_io<T: Send + 'static>(
    root: std::path::PathBuf,
    work: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let waiting = LOCAL_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())?;
    let seat = LOCAL_IO.acquire().await.map_err(|e| e.to_string())?;
    drop(waiting);
    let (send, receive) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _physical_seat = seat;
        if !send.is_closed() {
            let _ = send.send(work(&root));
        }
    });
    receive.await.map_err(|e| e.to_string())?
}

/// Opens one and puts it in front; answers its id. Both arguments may
/// be empty — that is the fresh tab the 「+」 mints.
/// `after`, where given, is the tab it opens beside (a page's new
/// window, UX-42 §15).
pub fn open(
    root: &Path,
    kind: &str,
    device: &str,
    url: &str,
    session: &str,
    after: &str,
    view: Option<&str>,
    request: Option<&str>,
) -> Result<String, String> {
    tabs::open_requested(
        root,
        kind,
        device,
        url,
        session,
        after,
        view,
        request.unwrap_or(""),
    )
}

/// Points an open tab somewhere and names it. Refused by name for a tab
/// that is not there.
pub fn go(
    root: &Path,
    kind: &str,
    id: &str,
    device: &str,
    url: &str,
    title: &str,
    view: Option<&str>,
) -> Result<TabsOpen, String> {
    tabs::go_with_view(root, kind, id, device, url, title, view)?;
    Ok(list(root, kind))
}

pub fn focus(root: &Path, kind: &str, id: &str) -> Result<TabsOpen, String> {
    tabs::focus(root, kind, id)?;
    Ok(list(root, kind))
}

/// Pins or unpins one. A pinned tab refuses to close (`khor_node::tabs`).
pub fn pin(root: &Path, kind: &str, id: &str, on: bool) -> Result<TabsOpen, String> {
    tabs::pin(root, kind, id, on)?;
    Ok(list(root, kind))
}

pub fn close(root: &Path, kind: &str, id: &str) -> Result<TabsOpen, String> {
    tabs::close(root, kind, id)?;
    Ok(list(root, kind))
}

/// The whole list at once — what a drag that reorders the column
/// spells. **Ids are still the node's to mint**: a row carrying one
/// this machine never minted is refused rather than trusted.
pub fn save_all(root: &Path, kind: &str, want: &TabsOpen) -> Result<TabsOpen, String> {
    save_rows(root, kind, want)?;
    Ok(list(root, kind))
}

pub(crate) fn save_rows(root: &Path, kind: &str, want: &TabsOpen) -> Result<(), String> {
    let open = tabs::Open {
        tabs: want
            .tabs
            .iter()
            .map(|t| tabs::Tab {
                id: t.id.clone(),
                device: t.device.clone(),
                url: t.url.clone(),
                title: t.title.clone(),
                pinned: t.pinned,
                // Kept from the file by `save_all`, like `pinned`.
                touched: 0,
                session: String::new(),
                view: None,
                request: String::new(),
            })
            .collect(),
        active: want.active.clone(),
    };
    tabs::save_all(root, kind, &open)
}

/// Identifier-only reorder never overwrites another process's row or focus.
pub fn reorder(root: &Path, kind: &str, session: &str, ids: &[String]) -> Result<TabsOpen, String> {
    tabs::reorder(root, kind, session, ids)?;
    Ok(list(root, kind))
}

#[cfg(test)]
mod local_io_tests {
    use super::*;
    #[test]
    fn actual_local_tab_work_keeps_its_seat_after_caller_cancel_and_skips_queued_cancel() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (entered, started) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        let first = rt.spawn(local_io(std::path::PathBuf::new(), move |_| {
            entered.send(()).unwrap();
            held.recv().unwrap();
            Ok(())
        }));
        started
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        first.abort();
        assert_eq!(
            LOCAL_IO.available_permits(),
            0,
            "physical work still owns the seat"
        );
        let wrote = Arc::new(AtomicBool::new(false));
        let called = wrote.clone();
        let second = rt.spawn(local_io(std::path::PathBuf::new(), move |_| {
            called.store(true, Ordering::Release);
            Ok(())
        }));
        rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while LOCAL_WAITING.available_permits() != 7 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        });
        second.abort();
        rt.block_on(async {
            assert!(second.await.unwrap_err().is_cancelled());
        });
        release.send(()).unwrap();
        rt.block_on(local_io(std::path::PathBuf::new(), |_| Ok(())))
            .unwrap();
        assert!(
            !wrote.load(Ordering::Acquire),
            "a cancelled waiting write never runs later"
        );
        assert_eq!(LOCAL_IO.available_permits(), 1);
        assert_eq!(LOCAL_WAITING.available_permits(), 8);
    }
}
