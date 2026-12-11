//! Browser leases belong to the Web credential and a live browser view.
use khor_gui_core::AttachmentKind;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const VIEW_LIMIT: usize = 128;
const IDLE: Duration = Duration::from_secs(180);

#[derive(serde::Deserialize)]
pub(super) struct Begin {
    id: String,
    kind: AttachmentKind,
}

struct View {
    begin: Begin,
    key: String,
    last_seen: Instant,
}

pub(super) struct Views {
    root: PathBuf,
    active: Mutex<HashMap<String, View>>,
    opened: Notify,
}

impl Views {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            active: Mutex::default(),
            opened: Notify::new(),
        }
    }

    pub(super) fn track(&self, lease: String, begin: Begin, key: String) -> Result<(), String> {
        let mut active = self.active.lock().unwrap();
        if active.len() >= VIEW_LIMIT {
            drop(active);
            release(&self.root, &lease, begin);
            return Err("too many browser attachments".into());
        }
        active.insert(
            lease,
            View {
                begin,
                key,
                last_seen: Instant::now(),
            },
        );
        self.opened.notify_one();
        Ok(())
    }

    pub(super) fn touch(
        &self,
        id: &str,
        lease: &str,
        kind: AttachmentKind,
        key: &str,
    ) -> Result<(), String> {
        let mut active = self.active.lock().unwrap();
        let Some(view) = active.get_mut(lease) else {
            return Err("attachment is closed".into());
        };
        let now = Instant::now();
        if view.begin.id != id
            || view.begin.kind != kind
            || view.key != key
            || now.duration_since(view.last_seen) >= IDLE
        {
            return Err("attachment is closed".into());
        }
        view.last_seen = now;
        Ok(())
    }

    pub(super) fn forget(&self, lease: &str) {
        self.active.lock().unwrap().remove(lease);
    }

    pub(super) async fn wait_for_view(&self) {
        loop {
            let opened = self.opened.notified();
            if !self.active.lock().unwrap().is_empty() {
                return;
            }
            opened.await;
        }
    }

    pub(super) fn reap(&self) {
        // Entries opened or touched after the read began may already
        // belong to a newer credential. Leave those for the next pass.
        let checked_at = Instant::now();
        let key = super::key::read(&self.root);
        let mut active = self.active.lock().unwrap();
        let retired = active
            .extract_if(|_, view| {
                view.last_seen <= checked_at
                    && (checked_at.duration_since(view.last_seen) >= IDLE
                        || key
                            .as_ref()
                            .is_ok_and(|current| current.as_ref() != Some(&view.key)))
            })
            .collect::<Vec<_>>();
        drop(active);
        for (lease, view) in retired {
            release(&self.root, &lease, view.begin);
        }
    }
}

impl Drop for Views {
    fn drop(&mut self) {
        let active = self
            .active
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (lease, view) in active.drain() {
            release(&self.root, &lease, view.begin);
        }
    }
}

fn release(root: &Path, lease: &str, begin: Begin) {
    let _ = match begin.kind {
        AttachmentKind::Chat => khor_gui_core::chat::chat_leave(root, &begin.id, lease),
        AttachmentKind::Terminal => khor_gui_core::term::term_leave(root, &begin.id, lease),
    };
}
