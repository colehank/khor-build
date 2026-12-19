//! Android-only native page bookkeeping (C2 MVP).
//!
//! `hold_loopback` leases are owned by Rust and must outlive the `open_page`
//! call that acquired them: the page may later navigate back to an earlier
//! loopback origin. They are dropped only when the tab is closed.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use khor_gui_core::web::LoopbackLease;

fn held() -> &'static Mutex<HashMap<String, Vec<LoopbackLease>>> {
    static HELD: OnceLock<Mutex<HashMap<String, Vec<LoopbackLease>>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

pub fn keep_loopback(tab: &str, lease: LoopbackLease) {
    if let Ok(mut held) = held().lock() {
        held.entry(tab.to_owned()).or_default().push(lease);
    }
}

/// Close drops every loopback lease this tab accumulated.
pub fn forget(tab: &str) {
    if let Ok(mut held) = held().lock() {
        held.remove(tab);
    }
}
