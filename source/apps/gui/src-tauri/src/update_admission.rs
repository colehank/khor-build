use khor_gui_core::updates::UpdateBlocker;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

pub(crate) struct AdmissionFailure {
    pub(crate) blocked: Vec<UpdateBlocker>,
    pub(crate) detail: String,
}

struct Request {
    nonce: String,
    replies: BTreeMap<String, Option<Vec<UpdateBlocker>>>,
}

#[derive(Default)]
pub(crate) struct UpdateAdmission {
    request: Mutex<Option<Request>>,
    changed: tokio::sync::Notify,
}

pub(crate) struct RestartPermit {
    app: AppHandle,
    admission: Arc<UpdateAdmission>,
    nonce: String,
}

impl Drop for RestartPermit {
    fn drop(&mut self) {
        self.admission.release(&self.app, &self.nonce);
    }
}

impl UpdateAdmission {
    pub(crate) async fn prepare(
        self: &Arc<Self>,
        app: &AppHandle,
        automatic: bool,
    ) -> Result<RestartPermit, AdmissionFailure> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(1);
        let nonce = format!(
            "{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let labels = content_windows(app);
        if labels.is_empty() {
            return Err(unavailable(khor_catalog::gui::update_no_windows()));
        }
        if let Some(failure) = editor_failure(&labels) {
            return Err(failure);
        }
        {
            let mut request = self
                .request
                .lock()
                .map_err(|_| unavailable(khor_catalog::gui::update_admission_unavailable()))?;
            if request.is_some() {
                return Err(unavailable(khor_catalog::gui::update_preparing()));
            }
            *request = Some(Request {
                nonce: nonce.clone(),
                replies: labels.iter().map(|label| (label.clone(), None)).collect(),
            });
        }
        let permit = RestartPermit {
            app: app.clone(),
            admission: self.clone(),
            nonce: nonce.clone(),
        };
        for label in &labels {
            app.emit_to(
                label,
                "app-update:prepare",
                &khor_gui_core::updates::UpdatePreparation {
                    nonce: nonce.clone(),
                    automatic,
                },
            )
            .map_err(|error| {
                unavailable(khor_catalog::gui::update_window_send_failed(
                    window_name(label),
                    error.to_string(),
                ))
            })?;
        }
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let changed = self.changed.notified();
                if let Some(result) = self.result(&nonce) {
                    break result;
                }
                changed.await;
            }
        })
        .await;
        // A closed original window cannot reply. Diagnose the membership
        // change before calling its missing reply a renderer timeout.
        let after = content_windows(app);
        if let Some(failure) = membership_failure(&labels, &after) {
            return Err(failure);
        }
        match result {
            Ok(Ok(())) => {}
            _ => return Err(self.failure(&nonce)),
        }
        Ok(permit)
    }

    fn result(&self, nonce: &str) -> Option<Result<(), Vec<UpdateBlocker>>> {
        let request = self.request.lock().ok()?;
        let request = request.as_ref().filter(|request| request.nonce == nonce)?;
        if request.replies.values().any(Option::is_none) {
            return None;
        }
        let mut blocked = Vec::new();
        for reason in request.replies.values().flatten().flatten() {
            if !blocked.contains(reason) {
                blocked.push(*reason)
            }
        }
        Some(if blocked.is_empty() {
            Ok(())
        } else {
            Err(blocked)
        })
    }

    fn failure(&self, nonce: &str) -> AdmissionFailure {
        let request = self.request.lock().ok();
        let request = request
            .as_deref()
            .and_then(Option::as_ref)
            .filter(|request| request.nonce == nonce);
        request
            .map(Request::failure)
            .unwrap_or_else(|| unavailable(khor_catalog::gui::update_admission_unavailable()))
    }

    pub(crate) fn reply(
        &self,
        label: &str,
        nonce: &str,
        blocked: Vec<UpdateBlocker>,
    ) -> Result<(), String> {
        let mut request = self
            .request
            .lock()
            .map_err(|_| "update admission is unavailable")?;
        let request = request
            .as_mut()
            .filter(|request| request.nonce == nonce)
            .ok_or("update preparation has expired")?;
        let reply = request
            .replies
            .get_mut(label)
            .ok_or("this window does not own an update preparation")?;
        if reply.is_some() {
            return Err("this window already answered the preparation".into());
        }
        *reply = Some(blocked);
        self.changed.notify_one();
        Ok(())
    }

    fn release(&self, app: &AppHandle, nonce: &str) {
        if let Ok(mut request) = self.request.lock() {
            if !request
                .as_ref()
                .is_some_and(|request| request.nonce == nonce)
            {
                return;
            }
            *request = None;
        }
        let _ = app.emit("app-update:resume", nonce);
    }
}

fn unavailable(detail: impl Into<String>) -> AdmissionFailure {
    AdmissionFailure {
        blocked: vec![UpdateBlocker::WindowNotReady],
        detail: detail.into(),
    }
}

fn window_name(label: &str) -> String {
    match label {
        "main" => khor_catalog::gui::update_window_main().to_owned(),
        "settings" => khor_catalog::gui::update_window_settings().to_owned(),
        _ => khor_catalog::gui::update_window_editor(label),
    }
}

// External VS Code windows do not load the App's update lifecycle. They
// cannot acknowledge a checkpoint. Never silently close an unconfirmed editor
// or wait for a reply that this window has no code to send.
fn editor_failure(labels: &BTreeSet<String>) -> Option<AdmissionFailure> {
    let details: Vec<_> = labels
        .iter()
        .filter(|label| label.starts_with("code:"))
        .map(|label| khor_catalog::gui::update_close_editor(window_name(label)))
        .collect();
    (!details.is_empty()).then(|| unavailable(details.join(" · ")))
}

fn membership_failure(
    before: &BTreeSet<String>,
    after: &BTreeSet<String>,
) -> Option<AdmissionFailure> {
    let details: Vec<_> = after
        .difference(before)
        .map(|label| khor_catalog::gui::update_window_opened(window_name(label)))
        .chain(
            before
                .difference(after)
                .map(|label| khor_catalog::gui::update_window_closed(window_name(label))),
        )
        .collect();
    (!details.is_empty()).then(|| unavailable(details.join(" · ")))
}

fn blocker_name(reason: UpdateBlocker) -> String {
    use khor_catalog::gui;
    match reason {
        UpdateBlocker::UnsavedFiles => gui::update_save_files(),
        UpdateBlocker::Attachments => gui::update_finish_attachments(),
        UpdateBlocker::UnconfirmedSends => gui::update_finish_sends(),
        UpdateBlocker::DraftStorage | UpdateBlocker::NavigationStorage => {
            gui::update_draft_storage()
        }
        UpdateBlocker::WindowNotReady => gui::update_window_not_ready(),
        UpdateBlocker::InputInProgress => gui::update_finish_input(),
        UpdateBlocker::UserActive => gui::update_later(),
    }
    .to_owned()
}

impl Request {
    fn failure(&self) -> AdmissionFailure {
        let mut blocked = Vec::new();
        let mut details = Vec::new();
        for (label, reply) in &self.replies {
            let reasons = match reply {
                None => {
                    details.push(khor_catalog::gui::update_window_timeout(
                        window_name(label),
                        5,
                    ));
                    vec![UpdateBlocker::WindowNotReady]
                }
                Some(reasons) => {
                    if !reasons.is_empty() {
                        details.push(khor_catalog::gui::update_window_blocked(
                            window_name(label),
                            reasons
                                .iter()
                                .map(|reason| blocker_name(*reason))
                                .collect::<Vec<_>>()
                                .join(" · "),
                        ));
                    }
                    reasons.clone()
                }
            };
            for reason in reasons {
                if !blocked.contains(&reason) {
                    blocked.push(reason);
                }
            }
        }
        if blocked.is_empty() {
            return unavailable(khor_catalog::gui::update_admission_unavailable());
        }
        AdmissionFailure {
            blocked,
            detail: details.join(" · "),
        }
    }
}

fn content_windows(app: &AppHandle) -> BTreeSet<String> {
    // A native window can own the App webview plus browsing child views.
    // Tauri excludes those parents from webview_windows(); checkpoints belong
    // to native content windows regardless of their current webview count.
    app.windows()
        .keys()
        .filter(|label| {
            label.as_str() == "main" || label.as_str() == "settings" || label.starts_with("code:")
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_original_window_must_checkpoint_and_late_or_duplicate_answers_cannot_replace_it() {
        let admission = UpdateAdmission::default();
        *admission.request.lock().unwrap() = Some(Request {
            nonce: "new".into(),
            replies: [("main".into(), None), ("code:one".into(), None)].into(),
        });
        assert!(admission.reply("main", "old", vec![]).is_err());
        assert!(admission.reply("page:external", "new", vec![]).is_err());
        admission.reply("main", "new", vec![]).unwrap();
        assert!(
            admission.result("new").is_none(),
            "main cannot declare another editor safe"
        );
        admission
            .reply("code:one", "new", vec![UpdateBlocker::UnsavedFiles])
            .unwrap();
        assert_eq!(
            admission.result("new"),
            Some(Err(vec![UpdateBlocker::UnsavedFiles]))
        );
        assert!(admission.reply("code:one", "new", vec![]).is_err());
        assert_eq!(
            admission.result("new"),
            Some(Err(vec![UpdateBlocker::UnsavedFiles]))
        );
    }
    #[test]
    fn update_timeout_names_only_windows_that_have_not_answered() {
        let request = Request {
            nonce: "current".into(),
            replies: [("main".into(), Some(vec![])), ("settings".into(), None)].into(),
        };
        let failure = request.failure();
        assert_eq!(failure.blocked, vec![UpdateBlocker::WindowNotReady]);
        assert!(failure.detail.contains(&window_name("settings")));
        assert!(!failure.detail.contains(&window_name("main")));
        assert!(failure.detail.contains('5'));
    }

    #[test]
    fn update_rejection_keeps_each_windows_reason_even_when_another_times_out() {
        let request = Request {
            nonce: "current".into(),
            replies: [
                (
                    "main".into(),
                    Some(vec![
                        UpdateBlocker::UnsavedFiles,
                        UpdateBlocker::Attachments,
                    ]),
                ),
                ("settings".into(), None),
            ]
            .into(),
        };
        let failure = request.failure();
        assert_eq!(
            failure.blocked,
            vec![
                UpdateBlocker::UnsavedFiles,
                UpdateBlocker::Attachments,
                UpdateBlocker::WindowNotReady
            ]
        );
        for word in [
            window_name("main"),
            window_name("settings"),
            blocker_name(UpdateBlocker::UnsavedFiles),
            blocker_name(UpdateBlocker::Attachments),
        ] {
            assert!(
                failure.detail.contains(&word),
                "missing {word} from {}",
                failure.detail
            );
        }
    }

    #[test]
    fn update_external_editors_require_explicit_closing_instead_of_impossible_replies() {
        let labels = [
            "main".into(),
            "settings".into(),
            "code:mac-mini".into(),
            "code:lab".into(),
        ]
        .into();
        let failure = editor_failure(&labels).unwrap();
        assert!(failure.detail.contains("code:mac-mini"));
        assert!(failure.detail.contains("code:lab"));
        assert!(!failure.detail.contains(&window_name("main")));
        assert!(editor_failure(&["main".into(), "settings".into()].into()).is_none());
    }

    #[test]
    fn update_window_membership_reports_both_opened_and_closed_windows() {
        let before = ["main".into(), "settings".into()].into();
        let after = ["main".into(), "code:lab".into()].into();
        let failure = membership_failure(&before, &after).unwrap();
        assert!(
            failure
                .detail
                .contains(&khor_catalog::gui::update_window_opened(window_name(
                    "code:lab"
                )))
        );
        assert!(
            failure
                .detail
                .contains(&khor_catalog::gui::update_window_closed(window_name(
                    "settings"
                )))
        );
        assert!(membership_failure(&before, &before).is_none());
    }
}
