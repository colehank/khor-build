//! Process-local constructor denial for actual legacy-owner integration tests.
//! The feature is enabled by test consumers only. It does not lock the store
//! that an unmodified published reader in another process must still use.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

pub const CONSTRUCTION_FENCED: &str = "NodeConstructionFencedForAcceptance";

fn fences() -> &'static Mutex<HashMap<PathBuf, Arc<AtomicUsize>>> {
    static FENCES: OnceLock<Mutex<HashMap<PathBuf, Arc<AtomicUsize>>>> = OnceLock::new();
    FENCES.get_or_init(Default::default)
}

/// Refuse construction at this root in the current process, across all
/// executor threads, until this guard is dropped. Count actual denied entries
/// so a client cannot turn a constructor refusal into a plausible result.
pub struct ConstructorFence {
    root: PathBuf,
    denied: Arc<AtomicUsize>,
}

impl ConstructorFence {
    pub fn new(root: &Path) -> Self {
        assert!(root.is_absolute(), "acceptance fixture roots are absolute");
        let mut fences = fences().lock().unwrap_or_else(|p| p.into_inner());
        assert!(!fences.contains_key(root), "fixture already fenced");
        let denied = Arc::new(AtomicUsize::new(0));
        fences.insert(root.into(), denied.clone());
        Self {
            root: root.into(),
            denied,
        }
    }

    pub fn denied(&self) -> usize {
        self.denied.load(Ordering::SeqCst)
    }
}

impl Drop for ConstructorFence {
    fn drop(&mut self) {
        let removed = fences()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.root);
        assert!(removed.is_some_and(|count| Arc::ptr_eq(&count, &self.denied)));
    }
}

pub(crate) fn require_constructor(root: &Path) -> Result<(), String> {
    let fences = fences().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(denied) = fences.get(root) {
        denied.fetch_add(1, Ordering::SeqCst);
        return Err(CONSTRUCTION_FENCED.into());
    }
    Ok(())
}
