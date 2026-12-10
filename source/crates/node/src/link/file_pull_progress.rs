//! A leased local progress connection owns one original road operation.
use std::{path::Path, sync::Arc, time::Duration};

use khor_catalog::msg;
use tokio::{io::AsyncWriteExt, sync::Semaphore};

use crate::{Node, deadline, ipc, road::Job};

static STREAMS: Semaphore = Semaphore::const_new(4);
struct CancelOnDrop<'a>(&'a Job);
impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        self.0.request_stop();
    }
}

impl Node {
    pub(super) async fn receive_file_pull_progress(
        self: &Arc<Self>,
        stream: tokio::net::TcpStream,
        machine: String,
        path: String,
        dir: String,
        authenticated: bool,
        by: Option<tokio::time::Instant>,
    ) -> Result<(), String> {
        let (mut reader, mut writer) = stream.into_split();
        let refusal = if !authenticated {
            Some(msg::handoff_wrong_cookie().to_owned())
        } else if by.is_none() {
            Some("pull progress requires a caller lease".into())
        } else {
            None
        };
        let by = deadline::earlier(
            by.or_else(|| Some(tokio::time::Instant::now() + ipc::DEADLINE_LOCAL)),
        );
        deadline::wait(by, async {
            if let Some(why) = refusal {
                ipc::pull_progress::send(&mut writer, &ipc::Reply::Refused { why }).await?;
                return writer.shutdown().await.map_err(|error| error.to_string());
            }
            let _seat = match STREAMS.try_acquire() {
                Ok(seat) => seat,
                Err(_) => {
                    ipc::pull_progress::send(&mut writer, &ipc::Reply::Refused { why: msg::storage_io_busy().into() }).await?;
                    return writer.shutdown().await.map_err(|error| error.to_string());
                }
            };
            let job = Job::default();
            let _cancel = CancelOnDrop(&job);
            ipc::lease::within(&mut reader, by, async {
                let mut transfer = Box::pin(self.pull_path_progress(&machine, &path, Path::new(&dir), &job));
                let mut tick = tokio::time::interval(Duration::from_millis(50));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut last = (0, 0);
                loop {
                    tokio::select! {
                        result = &mut transfer => {
                            let reply = match result {
                                Ok(dest) => ipc::Reply::Pulled { moved: job.moved.load(std::sync::atomic::Ordering::Relaxed), dest: dest.display().to_string() },
                                Err(why) => ipc::Reply::Refused { why },
                            };
                            ipc::pull_progress::send(&mut writer, &reply).await?;
                            return writer.shutdown().await.map_err(|error| error.to_string());
                        }
                        _ = tick.tick() => {
                            let now = (job.moved.load(std::sync::atomic::Ordering::Relaxed), job.total.load(std::sync::atomic::Ordering::Relaxed));
                            if now != last {
                                ipc::pull_progress::send(&mut writer, &ipc::Reply::PullProgress { moved: now.0, total: now.1 }).await?;
                                last = now;
                            }
                        }
                    }
                }
            }).await
        }).await.map_err(|_| msg::serve_op_timed_out("PullProgress", ipc::DEADLINE_TRANSFER.as_secs()))?
    }
}
