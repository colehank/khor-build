//! The workspace landing's data layer: the declared workspaces, shaped
//! for the screen. What a workspace *is* is decided in the node
//! (`khor_node::workspace`, `khor_sync::workspaces`); this layer
//! renames fields for TS and decides nothing.
//!
//! # One read, not one question per machine
//!
//! This used to ask every machine for its own list, because the list
//! was derived from records that lived on each disk. It is a
//! replicated table now, so the whole list is on this disk and the
//! landing reads it once — there is no 「那台机器答不了」state to
//! paint, because no machine was asked.
//!
//! What still needs a far machine is what a row *shows*: its git marks
//! and when it last changed. Those are asked per row, by the face, and
//! a machine that cannot answer leaves those two corners blank while
//! the row stays exactly where it is.

use std::path::Path;

use khor_node::{
    Node,
    face_edits::{self, PlaceEdit},
};

pub use khor_node::face_places::WorkspaceRow;

/// Every workspace, pinned first then by path — this machine's copy of
/// the table, no network (`khor_node::Node::workspaces`).
pub async fn workspaces(root: &Path) -> Result<Vec<WorkspaceRow>, String> {
    khor_node::face_places::workspaces(root).await
}

/// Declares a directory a workspace. `machine` empty is this one.
/// **The one call here that goes out on the wire**, and only to ask
/// whether that path is a directory (`Node::ws_add`).
pub async fn ws_add(root: &Path, machine: &str, path: &str) -> Result<(), String> {
    face_edits::place(
        root,
        PlaceEdit::WorkspaceAdd {
            machine: machine.into(),
            path: path.into(),
        },
    )
    .await
}

/// Takes it off the list. **The directory is not touched** (user,
/// 2026-09-14).
///
/// **`device` and not `machine`**, for both of these and for
/// `khor_node::Node::ws_write`'s reason: a row whose machine has left
/// the device table has no name, and it is exactly the row somebody
/// needs to take off. The face has the id on every row, so it hands
/// over the id.
pub async fn ws_rm(root: &Path, device: &str, path: &str) -> Result<(), String> {
    face_edits::place(
        root,
        PlaceEdit::WorkspaceRemove {
            device: device.into(),
            path: path.into(),
        },
    )
    .await
}

/// Floats it to the top, or lets it back down. `on` is explicit for the
/// reason every pin API's is (`api.ts`).
pub async fn ws_pin(root: &Path, device: &str, path: &str, on: bool) -> Result<(), String> {
    face_edits::place(
        root,
        PlaceEdit::WorkspacePin {
            device: device.into(),
            path: path.into(),
            on,
        },
    )
    .await
}

/// When that directory last changed, ms since the epoch; `0` where
/// there was nothing to date (`khor_node::workspace::touched`).
///
/// Asked per row, of the machine holding the files. A machine that
/// cannot answer refuses, and the face paints no time rather than a
/// wrong one.
pub async fn touched(root: &Path, machine: &str, path: &str) -> Result<i64, String> {
    if let Some(at_ms) = khor_node::NodeClient::new(root)
        .touched_on_resident(machine, path)
        .await?
    {
        return Ok(at_ms);
    }
    Node::open_async(root.to_path_buf())
        .await?
        .touched(machine, path)
        .await
}
