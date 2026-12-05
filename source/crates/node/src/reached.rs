//! The cached port belongs to its current terminal attachments and actual serve.
use crate::SessionId;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, Weak},
};
use tokio::{
    sync::{OwnedMutexGuard, oneshot},
    task::JoinHandle,
};

#[derive(Default)]
pub(crate) struct Registry {
    pub(crate) pipes: tokio::sync::Mutex<HashMap<SessionId, Pipe>>,
    changes: Mutex<HashMap<SessionId, Weak<tokio::sync::Mutex<()>>>>,
}

impl Registry {
    /// A slow peer may delay another operation on this session, never another
    /// session. Weak entries disappear once their active operations finish.
    pub(crate) async fn change(&self, id: &SessionId) -> OwnedMutexGuard<()> {
        let gate = {
            let mut changes = self.changes.lock().unwrap_or_else(|e| e.into_inner());
            changes.retain(|_, entry| entry.strong_count() != 0);
            if let Some(gate) = changes.get(id).and_then(Weak::upgrade) {
                gate
            } else {
                let gate = Arc::new(tokio::sync::Mutex::new(()));
                changes.insert(id.clone(), Arc::downgrade(&gate));
                gate
            }
        };
        gate.lock_owned().await
    }

    pub(crate) async fn close(&self, id: &SessionId) {
        let mut pipes = self.pipes.lock().await;
        if let Some(pipe) = pipes.get_mut(id) {
            pipe.close().await;
        }
        pipes.remove(id);
    }

    pub(crate) async fn close_all(&self) {
        let mut pipes = self.pipes.lock().await;
        // Keep the joins registered if the original shutdown waiter expires.
        for pipe in pipes.values_mut() {
            pipe.signal_stop();
        }
        for pipe in pipes.values_mut() {
            pipe.close().await;
        }
        pipes.clear();
    }

    pub(crate) async fn reap(&self) {
        self.pipes.lock().await.retain(|_, pipe| !pipe.finished());
    }
}

pub(crate) struct Pipe {
    pub(crate) addr: SocketAddr,
    pub(crate) far: u16,
    pub(crate) stop: Option<oneshot::Sender<()>>,
    pub(crate) task: Option<JoinHandle<()>>,
}

impl Pipe {
    pub(crate) fn finished(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub(crate) fn running(&self) -> bool {
        self.stop.is_some() && !self.finished()
    }
    fn signal_stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
    pub(crate) async fn close(&mut self) {
        self.signal_stop();
        if let Some(task) = self.task.as_mut() {
            let _ = task.await;
            self.task = None;
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.signal_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn a_session_change_waits_for_its_own_inflight_reach_without_blocking_another_session() {
        let registry = Arc::new(Registry::default());
        let id = SessionId("shell/inflight".into());
        let held = registry.change(&id).await;
        let next = registry.clone();
        let same_id = id.clone();
        let (waiting, waiting_for) = oneshot::channel();
        let (closed, mut closed_at) = oneshot::channel();
        let close = tokio::spawn(async move {
            let _ = waiting.send(());
            let _guard = next.change(&same_id).await;
            let _ = closed.send(());
        });
        waiting_for.await.unwrap();
        let other = tokio::time::timeout(
            Duration::from_secs(1),
            registry.change(&SessionId("shell/independent".into())),
        )
        .await
        .unwrap();
        assert!(matches!(
            closed_at.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        drop(other);
        drop(held);
        tokio::time::timeout(Duration::from_secs(1), closed_at)
            .await
            .unwrap()
            .unwrap();
        close.await.unwrap();
        // Closed sessions do not leave an unbounded lock/tombstone table.
        for n in 0..1000 {
            drop(
                registry
                    .change(&SessionId(format!("shell/completed-{n}")))
                    .await,
            );
        }
        assert_eq!(registry.changes.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cancelling_close_keeps_its_registered_join_until_the_original_listener_retires() {
        let registry = Arc::new(Registry::default());
        let id = SessionId("shell/cancelled-close".into());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let (signalled, stopping) = oneshot::channel();
        let (release, wait) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = stopped.await;
            let _ = signalled.send(());
            let _ = wait.await;
            drop(listener);
        });
        registry.pipes.lock().await.insert(
            id.clone(),
            Pipe {
                addr,
                far: addr.port(),
                stop: Some(stop),
                task: Some(task),
            },
        );
        let closing = registry.clone();
        let close_id = id.clone();
        let close = tokio::spawn(async move { closing.close(&close_id).await });
        stopping.await.unwrap();
        close.abort();
        assert!(close.await.unwrap_err().is_cancelled());
        assert!(!registry.pipes.lock().await[&id].finished());
        let live = tokio::net::TcpStream::connect(addr).await.unwrap();
        release.send(()).unwrap();
        registry.close_all().await;
        assert!(registry.pipes.lock().await.is_empty());
        drop(live);
        assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    }
}
