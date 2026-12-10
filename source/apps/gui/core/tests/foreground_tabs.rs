//! Local tab state survives Node lifecycle; legacy pins use the actual owner.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, runtime};
use khor_gui_core::client::Client;
use serde_json::json;
use std::{fs, path::Path, time::Duration};

async fn list(client: &Client, _root: &Path, kind: &str) -> khor_gui_core::tabs::TabsOpen {
    client.tabs_list(kind).await.unwrap()
}

// Seed the original persisted legacy documents through their public API.
// Production no longer offers pin_web/pin_dir mutation methods on Node.
fn seed_legacy_pins(owner: &Served<'_>, url: &str, directory: Option<&str>) {
    let home = owner.node.device().hex();
    let peer = khor_sync::chat::ChatDoc::fresh_peer();
    let pages = khor_sync::store::load_pile::<khor_sync::webpins::WebPinDoc>(
        &khor_sync::webpins::webpins_dir(&owner.root.0),
        peer,
    )
    .unwrap();
    pages
        .doc
        .set(&khor_sync::webpins::key(&home, url), true)
        .unwrap();
    let mut store = pages.store;
    store.flush(&pages.doc).unwrap();
    assert_eq!(
        owner.node.web_pins().unwrap(),
        vec![(home.clone(), url.to_owned())]
    );
    if let Some(directory) = directory {
        let folders = khor_sync::store::load_pile::<khor_sync::dirpins::DirPinDoc>(
            &khor_sync::dirpins::dirpins_dir(&owner.root.0),
            peer,
        )
        .unwrap();
        folders
            .doc
            .set(&khor_sync::dirpins::key(&home, directory), true)
            .unwrap();
        let mut store = folders.store;
        store.flush(&folders.doc).unwrap();
        assert_eq!(
            owner.node.dir_pins().unwrap(),
            vec![(home, directory.to_owned())]
        );
    }
    eprintln!("LEGACY_PIN_SEED_VISIBLE_FROM_ACTUAL_OWNER");
}

#[test]
fn local_tabs_list_before_startup_never_constructs_an_identity() {
    let rt = runtime();
    let root = Scratch::new("tabs-before-start");
    let id = khor_node::tabs::open_beside(&root.0, "page", "exit", "https://kept", "session", "")
        .unwrap();
    let (client, startup) = Client::starting(root.0.clone());
    let rows = rt.block_on(list(&client, &root.0, "page"));
    root.observe(json!({"case":"local-tabs-before-start","identityAbsent":!root.0.join(".khor/identity.key").exists(),"endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),"rows":rows.tabs.len(),"expectedId":id}));
    assert_eq!(rows.active, id);
    assert_eq!(rows.tabs[0].session, "session");
    assert!(
        !root.0.join(".khor/identity.key").exists(),
        "local screen state must not open Node"
    );
    assert!(!root.0.join(".khor/endpoint.json").exists());
    startup.finished(Ok(()));
    assert_eq!(rt.block_on(list(&client, &root.0, "page")).active, id);
}

#[test]
fn actual_owner_migrates_legacy_pins_under_constructor_fence() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "tabs-pins-owned");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    seed_legacy_pins(&owner, "https://legacy-owned", Some("/srv/legacy-owned"));
    let front =
        khor_node::tabs::open_beside(&owner.root.0, "page", "", "https://front", "", "").unwrap();
    let held = owner.fence_without_metadata();
    let rows = rt.block_on(async {
        let by = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let rows = list(&owner.client, &owner.root.0, "page").await;
            if rows
                .tabs
                .iter()
                .any(|t| t.pinned && t.url == "https://legacy-owned")
                && owner.root.0.join(".khor/place-pins-moved.json").is_file()
            {
                break rows;
            }
            if tokio::time::Instant::now() >= by {
                break rows;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let adopted = rows
        .tabs
        .iter()
        .filter(|t| t.pinned && t.url == "https://legacy-owned")
        .collect::<Vec<_>>();
    let workspace = owner
        .node
        .workspaces()
        .unwrap()
        .iter()
        .any(|w| w.path == "/srv/legacy-owned" && w.pinned);
    owner.root.observe(json!({"case":"actual-tabs-pin-migration","constructorFenceProved":true,"identityKept":fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists(),"adopted":adopted.len(),"workspacePinned":workspace,"frontKept":rows.active==front}));
    assert_eq!(
        adopted.len(),
        1,
        "the actual Node must adopt the original legacy page"
    );
    assert_eq!(rows.active, front, "migration takes nobody's front tab");
    assert!(
        workspace,
        "the original directory becomes an owned pinned workspace"
    );
    let adopted = adopted[0].id.clone();
    khor_node::tabs::close(&owner.root.0, "page", &adopted).unwrap();
    rt.block_on(async {
        for _ in 0..8 {
            assert!(
                !list(&owner.client, &owner.root.0, "page")
                    .await
                    .tabs
                    .iter()
                    .any(|t| t.id == adopted)
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let marker: Vec<String> = serde_json::from_slice(
        &fs::read(owner.root.0.join(".khor/place-pins-moved.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(marker.len(), 2);
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    owner.close();
}

#[test]
fn local_tab_writes_keep_the_cli_backend_and_original_metadata_without_node() {
    let rt = runtime();
    let root = Scratch::new("tabs-local-writes");
    let (client, startup) = Client::starting(root.0.clone());
    rt.block_on(async {
        let first = client
            .tabs_open(
                "content".into(),
                "device".into(),
                "/kept".into(),
                "session".into(),
                "".into(),
                Some("file".into()),
                Some("opening-1".into()),
            )
            .await
            .unwrap();
        let duplicate = client
            .tabs_open(
                "content".into(),
                "other".into(),
                "different".into(),
                "session".into(),
                "".into(),
                None,
                Some("opening-1".into()),
            )
            .await
            .unwrap();
        assert_eq!(
            first, duplicate,
            "opening acknowledgement retry retains the original id"
        );
        let second =
            khor_node::tabs::open_beside(&root.0, "content", "device", "/second", "session", "")
                .unwrap();
        client
            .tabs_go(
                "content",
                first.clone(),
                "device".into(),
                "/renamed".into(),
                "Stored title".into(),
                Some("file".into()),
            )
            .await
            .unwrap();
        client.tabs_focus("content", first.clone()).await.unwrap();
        client
            .tabs_reorder(
                "content",
                "session".into(),
                vec![second.clone(), first.clone()],
            )
            .await
            .unwrap();
        let mut rows = client
            .tabs_pin("content", first.clone(), true)
            .await
            .unwrap();
        let before = serde_json::to_value(&khor_node::tabs::list(&root.0, "content")).unwrap();
        assert_eq!(rows.active, first);
        assert_eq!(rows.tabs[0].title, "Stored title");
        assert!(client.tabs_close("content", first.clone()).await.is_err());
        rows.tabs[0].session = "forged-session".into();
        rows.tabs[0].request = Some("forged-request".into());
        rows.tabs[0].touched = 1;
        rows.tabs[0].view = Some("commit".into());
        rows.tabs[0].pinned = false;
        client.tabs_save("content", rows).await.unwrap();
        let saved = khor_node::tabs::list(&root.0, "content");
        assert_eq!(
            serde_json::to_value(&saved).unwrap(),
            before,
            "save preserves the backend-owned metadata"
        );
        let mut invalid = client.tabs_list("content").await.unwrap();
        invalid.tabs[0].id = "never-minted".into();
        assert!(client.tabs_save("content", invalid).await.is_err());
        assert!(
            client.tabs_list("page").await.unwrap().tabs.is_empty(),
            "kinds remain separate"
        );
        startup.finished(Ok(()));
        client
            .tabs_pin("content", first.clone(), false)
            .await
            .unwrap();
        client.tabs_close("content", first).await.unwrap();
        assert_eq!(client.tabs_list("content").await.unwrap().active, second);
        khor_node::tabs::close(&root.0, "content", &second).unwrap();
        assert!(client.tabs_list("content").await.unwrap().tabs.is_empty());
    });
    assert!(!root.0.join(".khor/identity.key").exists());
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn external_tabs_migration_uses_the_actual_published_owner_and_local_cache() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "tabs-pins-external");
    let (client, startup) = Client::starting(owner.root.0.clone());
    startup.external_ready();
    seed_legacy_pins(&owner, "https://legacy-external", None);
    let held = owner.fence();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if client
                    .tabs_list("page")
                    .await
                    .unwrap()
                    .tabs
                    .iter()
                    .any(|t| t.pinned && t.url == "https://legacy-external")
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    });
    drop(held);
    owner.close();
    startup.finished(Ok(()));
    assert_eq!(rt.block_on(client.tabs_list("page")).unwrap().tabs.len(), 1);
}

#[test]
fn external_no_cap_tabs_send_no_unknown_request_and_keep_local_rows() {
    let rt = runtime();
    let root = Scratch::new("tabs-old-cap");
    let id = khor_node::tabs::open_beside(&root.0, "page", "exit", "https://old", "", "").unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"17".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"old-cap"}).to_string()).unwrap();
    let (client, startup) = Client::starting(root.0.clone());
    startup.external_ready();
    assert!(
        !rt.block_on(khor_node::face_edits::migrate_place_pins_on_resident(
            &root.0
        ))
        .unwrap()
    );
    rt.block_on(async {
        assert_eq!(client.tabs_list("page").await.unwrap().active, id);
        tokio::time::sleep(Duration::from_millis(30)).await;
    });
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(!root.0.join(".khor/identity.key").exists());
}
