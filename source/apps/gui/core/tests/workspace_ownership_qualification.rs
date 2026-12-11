//! The old product control uses existing APIs only, without the new Client methods.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, runtime};
use khor_node::face_edits::{PlaceEdit, resident_place};
use serde_json::json;
use std::fs;

#[test]
fn explicit_root_workspace_keeps_its_original_cold_add_pin_and_remove() {
    let rt = runtime();
    let root = Scratch::new("workspace-cold-positive");
    root.no_relays();
    let directory = root.0.join("original");
    fs::create_dir(&directory).unwrap();
    rt.block_on(khor_gui_core::workspaces::ws_add(
        &root.0,
        "",
        directory.to_str().unwrap(),
    ))
    .unwrap();
    let id = khor_node::Node::try_open(root.0.clone())
        .unwrap()
        .device_str()
        .to_owned();
    rt.block_on(khor_gui_core::workspaces::ws_pin(
        &root.0,
        &id,
        directory.to_str().unwrap(),
        true,
    ))
    .unwrap();
    assert!(
        khor_node::Node::try_open(root.0.clone())
            .unwrap()
            .workspaces()
            .unwrap()
            .iter()
            .any(|r| r.path == directory.to_str().unwrap() && r.pinned)
    );
    rt.block_on(khor_gui_core::workspaces::ws_rm(
        &root.0,
        &id,
        directory.to_str().unwrap(),
    ))
    .unwrap();
    assert!(
        khor_node::Node::try_open(root.0.clone())
            .unwrap()
            .workspaces()
            .unwrap()
            .is_empty()
    );
    assert!(directory.is_dir());
    root.observe(json!({"explicitRootColdPositive":true,"originalAddPinRemove":true,"directoryUnchanged":true,"identityCreatedByExplicitRoot":root.0.join(".khor/identity.key").is_file()}));
}

#[test]
fn retired_actual_workspace_writer_refuses_a_new_pin_and_keeps_the_original_row() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "workspace-retired");
    let directory = owner.root.0.join("original");
    fs::create_dir(&directory).unwrap();
    let path = directory.display().to_string();
    let device = owner.node.device_str().to_owned();
    rt.block_on(resident_place(
        owner.node.clone(),
        PlaceEdit::WorkspaceAdd {
            machine: String::new(),
            path: path.clone(),
        },
    ))
    .unwrap();
    assert!(
        owner
            .node
            .workspaces()
            .unwrap()
            .iter()
            .any(|r| r.path == path && !r.pinned)
    );
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    owner.close();
    let held = owner.fence();
    let reply = rt.block_on(resident_place(
        owner.node.clone(),
        PlaceEdit::WorkspacePin {
            device,
            path: path.clone(),
            on: true,
        },
    ));
    let pinned = owner
        .node
        .workspaces()
        .unwrap()
        .iter()
        .any(|r| r.path == path && r.pinned);
    let identity_kept = fs::read(owner.root.0.join(".khor/identity.key")).unwrap() == identity;
    owner.root.observe(json!({"actualServeReady":true,"actualNonhostingNode":!owner.node.hosts(),"actualNonterminalStopReturnedClosed":true,"constructorFenceProved":true,"originalUnpinnedRowExisted":true,"lateWriteRefused":reply.is_err(),"reply":reply,"rowBecamePinned":pinned,"identityKept":identity_kept,"actualDirectoryUnchanged":directory.is_dir(),"nativeAppExecuted":false}));
    assert!(
        reply.is_err() && !pinned && identity_kept,
        "an ended actual owner must not admit a workspace mutation"
    );
    drop(held);
}
