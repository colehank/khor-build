//! Real selected-owner transactions, with the original typed business operations.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use khor_node::{
    Node,
    face_accounts::{AccountEdit, AccountEdited},
    face_edits::{DeviceEdit, DeviceEdited, SessionEdit},
    face_network::{Action, Answer},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

const KEY: &str = "private-native-edit-fixture-only";
const RELAY: &str = "http://127.0.0.1:19/";

async fn session(client: &Client, id: &str, edit: SessionEdit) -> Result<(), String> {
    client.session_edit(id, edit).await
}
async fn device(client: &Client, edit: DeviceEdit) -> Result<DeviceEdited, String> {
    client.device_edit(edit).await
}
async fn account(client: &Client, edit: AccountEdit) -> Result<AccountEdited, String> {
    client.account_edit(edit).await
}
async fn network(client: &Client, action: Action) -> Result<Answer, String> {
    client.network(action).await
}
async fn register(client: &Client) -> Result<String, String> {
    client
        .register_account(
            "second native account",
            khor_node::Provider::Deepseek.word(),
            khor_node::AccountKind::Bill.word(),
            None,
            KEY,
            Some(10.0),
        )
        .await
}

fn outcome<T: serde::Serialize>(name: &str, result: Result<T, String>) -> Value {
    json!({"name":name,"correct":result.is_ok(),"reply":result})
}
fn refusal<T: serde::Serialize>(name: &str, result: Result<T, String>, expected: String) -> Value {
    json!({"name":name,"correct":result.as_ref().err()==Some(&expected),"reply":result})
}
fn seed(owner: &Served<'_>) -> (String, String) {
    let id = owner
        .node
        .open_ephemeral("shell", "original native edit row")
        .unwrap()
        .0;
    let account = owner
        .node
        .register_account(
            "original native account",
            khor_node::Provider::Deepseek,
            khor_node::AccountKind::Bill,
            None,
            KEY,
            Some(10.0),
        )
        .unwrap()
        .id;
    std::fs::create_dir(owner.root.0.join("watched")).unwrap();
    std::fs::create_dir(owner.root.0.join("receive")).unwrap();
    (id, account)
}

async fn exercise(client: &Client, node: &Node, id: &str, account_id: &str) -> Value {
    let here = node.device_str().to_owned();
    let machine = node.name().to_owned();
    let watch = node.root().join("watched").display().to_string();
    let receive = node.root().join("receive").display().to_string();
    let mut results = Vec::new();
    results.push(outcome(
        "rename_session",
        session(
            client,
            id,
            SessionEdit::Rename("changed through actual owner".into()),
        )
        .await,
    ));
    results.push(outcome(
        "pin_session",
        session(client, id, SessionEdit::Pin(true)).await,
    ));
    results.push(outcome(
        "seen",
        session(client, id, SessionEdit::Seen(Some(0))).await,
    ));
    results.push(outcome(
        "seen_snapshot",
        session(
            client,
            khor_node::wide::BROADCAST,
            SessionEdit::SeenSnapshot(Vec::new()),
        )
        .await,
    ));
    results.push(outcome(
        "rename_machine",
        device(
            client,
            DeviceEdit::Rename {
                id: here.clone(),
                name: "native owned machine".into(),
            },
        )
        .await,
    ));
    results.push(outcome(
        "pin_device",
        device(
            client,
            DeviceEdit::Pin {
                machine: machine.clone(),
                on: true,
            },
        )
        .await,
    ));
    results.push(outcome(
        "set_watch",
        device(
            client,
            DeviceEdit::Watch {
                machine: machine.clone(),
                paths: vec![watch.clone()],
            },
        )
        .await,
    ));
    results.push(outcome(
        "set_receive_dir",
        device(
            client,
            DeviceEdit::ReceiveDir {
                machine: machine.clone(),
                dir: receive.clone(),
            },
        )
        .await,
    ));
    // Resume is an action, not an idempotent preference update. Establish
    // its original paused precondition while keeping the typed call unchanged.
    khor_node::pause::set_on(node.root(), true).unwrap();
    assert!(khor_node::pause::is_on(node.root()));
    results.push(outcome(
        "set_machine_paused",
        device(
            client,
            DeviceEdit::Pause {
                machine: machine.clone(),
                on: false,
            },
        )
        .await,
    ));
    assert!(
        !khor_node::pause::is_on(node.root()),
        "the typed resume must actually clear the original pause state"
    );
    results.push(refusal(
        "forget_device",
        device(
            client,
            DeviceEdit::Forget {
                machine: machine.clone(),
            },
        )
        .await,
        khor_catalog::msg::cant_forget_self(node.shown_name()),
    ));
    results.push(outcome(
        "pin_account",
        account(
            client,
            AccountEdit::Pin {
                id: account_id.into(),
                on: true,
            },
        )
        .await,
    ));
    results.push(outcome(
        "rename_account",
        account(
            client,
            AccountEdit::Rename {
                id: account_id.into(),
                name: "renamed native account".into(),
            },
        )
        .await,
    ));
    results.push(outcome(
        "update_account",
        account(
            client,
            AccountEdit::Update {
                id: account_id.into(),
                name: "updated native account".into(),
                base_url: None,
                key: None,
                budget: Some(20.0),
                unit: None,
            },
        )
        .await,
    ));
    let key_kept =
        std::fs::read_to_string(node.root().join(".khor/keys").join(account_id)).unwrap() == KEY;
    results.push(outcome("register_account", register(client).await));
    results.push(outcome(
        "remove_account",
        account(
            client,
            AccountEdit::Remove {
                id: account_id.into(),
            },
        )
        .await,
    ));
    results.push(outcome(
        "network_settings",
        network(client, Action::Settings).await,
    ));
    results.push(outcome("relays", network(client, Action::Relays).await));
    let mut policy = khor_node::NetworkPolicy::self_hosted();
    policy.mdns = false;
    results.push(outcome(
        "set_network_policy",
        network(
            client,
            Action::Policy {
                policy: policy.clone(),
            },
        )
        .await,
    ));
    results.push(outcome(
        "set_relays",
        network(
            client,
            Action::SetRelays {
                wants: vec![khor_node::face_network::RelayWant {
                    url: RELAY.into(),
                    token: None,
                    qad: None,
                }],
                only_mine: true,
            },
        )
        .await,
    ));
    results.push(outcome(
        "set_preferred_relay",
        network(
            client,
            Action::Preferred {
                url: Some(RELAY.into()),
            },
        )
        .await,
    ));
    results.push(outcome(
        "restyle",
        network(
            client,
            Action::Restyle {
                machine: here.clone(),
                colors: None,
                variant: Some(khor_node::Variant::ALL[0].key().into()),
                shape: None,
            },
        )
        .await,
    ));
    let profile = khor_node::NetworkProfile {
        version: 1,
        policy,
        relays: vec![khor_node::ProfileRelay {
            url: RELAY.into(),
            qad: None,
        }],
        preferred: Some(RELAY.into()),
    };
    results.push(outcome(
        "import_network_profile",
        network(
            client,
            Action::Import {
                input: serde_json::to_string(&profile).unwrap(),
                key: None,
            },
        )
        .await,
    ));
    results.push(refusal(
        "refresh_network_profile",
        network(client, Action::Refresh).await,
        khor_catalog::msg::no_network_profile_source().to_owned(),
    ));
    let stored =
        node.sessions().unwrap().iter().any(|row| {
            row.session.id.0 == id && row.session.title == "changed through actual owner"
        }) && node.watch_of(&here) == vec![watch]
            && !node
                .accounts()
                .unwrap()
                .iter()
                .any(|row| row.id == account_id)
            && key_kept;
    assert_eq!(results.len(), 23);
    json!({"correctActions":results.iter().filter(|r|r["correct"]==true).count(),"results":results,"storedOriginalSemantics":stored,"missingKeyKeptOriginal":key_kept})
}

#[test]
fn actual_owner_performs_all_typed_edits_without_endpoint_discovery_or_a_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "metadata-edits-owner");
    let (id, account_id) = seed(&owner);
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let fence = owner.fence_without_metadata();
    let result = rt.block_on(exercise(&owner.client, &owner.node, &id, &account_id));
    owner.root.observe(json!({"case":"actual-metadata-edits-owner","constructorFenceProved":true,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists(),"sameActualArc":std::sync::Arc::ptr_eq(&owner.node,&owner.client.node().unwrap().unwrap()),"identityKept":std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"operations":result}));
    assert_eq!(result["correctActions"], 23);
    assert_eq!(result["storedOriginalSemantics"], true);
    assert_eq!(result["missingKeyKeptOriginal"], true);
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(fence);
}

#[test]
fn external_owner_keeps_original_transactions_and_refusals_under_the_constructor_fence() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "metadata-edits-external");
    let (id, account_id) = seed(&owner);
    let external = fixture::external(&owner.root);
    let fence = owner.fence();
    let result = rt.block_on(exercise(&external, &owner.node, &id, &account_id));
    owner.root.observe(
        json!({"case":"metadata-edits-external","constructorFenceProved":true,"operations":result}),
    );
    assert_eq!(result["correctActions"], 23);
    assert_eq!(result["storedOriginalSemantics"], true);
    assert_eq!(result["missingKeyKeptOriginal"], true);
    assert!(external.node().unwrap().is_none());
    drop(fence);
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                walk(base, &path, out);
            } else if kind.is_file() {
                out.insert(
                    path.strip_prefix(base).unwrap().display().to_string(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, &root.join(".khor"), &mut out);
    out
}

async fn refused(client: &Client, id: &str, account_id: &str, here: &str) -> Vec<bool> {
    vec![
        session(client, id, SessionEdit::Rename("late rename".into()))
            .await
            .is_err(),
        device(
            client,
            DeviceEdit::Rename {
                id: here.into(),
                name: "late machine".into(),
            },
        )
        .await
        .is_err(),
        account(
            client,
            AccountEdit::Rename {
                id: account_id.into(),
                name: "late account".into(),
            },
        )
        .await
        .is_err(),
        network(client, Action::Preferred { url: None })
            .await
            .is_err(),
        register(client).await.is_err(),
    ]
}

#[test]
fn retained_actual_owner_refuses_every_edit_family_and_never_contacts_a_replacement() {
    let rt = runtime();
    let mut owner = Served::start_isolated_hosting(&rt, "metadata-edits-retired");
    let (id, account_id) = seed(&owner);
    owner.close();
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    assert!(owner.node.require_serving().is_err());
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    std::fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string()).unwrap();
    let before = files(&owner.root.0);
    let start = Instant::now();
    let result = rt.block_on(refused(
        &owner.client,
        &id,
        &account_id,
        owner.node.device_str(),
    ));
    assert!(result.iter().all(|v| *v));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(
        files(&owner.root.0) == before,
        "retired edits changed metadata"
    );
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    owner.root.observe(json!({"case":"metadata-edits-retired","allFamiliesRefused":result,"allMetadataBytesKept":true,"sameActualArcRetained":true}));
}

#[test]
fn starting_and_stopped_edits_refuse_without_creating_metadata() {
    let rt = runtime();
    let root = fixture::Scratch::new("metadata-edits-unavailable");
    let (client, startup) = Client::starting(root.0.clone());
    let start = Instant::now();
    let starting = rt.block_on(refused(&client, "fixture", "fixture", "fixture"));
    startup.finished(Ok(()));
    let stopped = rt.block_on(refused(&client, "fixture", "fixture", "fixture"));
    assert!(starting.iter().chain(&stopped).all(|v| *v));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
    root.observe(
        json!({"case":"metadata-edits-unavailable","starting":starting,"stopped":stopped}),
    );
}
