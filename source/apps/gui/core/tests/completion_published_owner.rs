//! Published completion keeps one existing owner; raw metadata does not open a client Node.
#![cfg(target_os = "linux")]
use khor_node::{Node, ipc, proto};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-completion-owner";
const REFUSAL: &str = "fixture definitive completion refusal";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-completion-published-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join(".khor")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(p.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            p.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(p)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("COMPLETION_PUBLISHED {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!(
            "retained published completion fixture: {}",
            self.0.display()
        );
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn fence(root: &Scratch) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
// Independent wire fixture compiles against the original product, before the
// tail-appended request/reply exist in its Rust enums.
#[derive(Deserialize)]
struct ProbeHandoff {
    cookie: String,
    op: ProbeOp,
}
#[derive(Deserialize)]
enum ProbeOp {
    FaceCompletion {
        machines: bool,
        sessions: bool,
        home: Option<String>,
    },
    Ls {
        machine: String,
        path: String,
    },
}
#[derive(Serialize)]
struct ProbeDevice {
    id: String,
    name: String,
}
#[derive(Serialize)]
struct ProbeSession {
    id: String,
    title: String,
}
#[derive(Serialize)]
struct ProbeRows {
    devices: Vec<ProbeDevice>,
    sessions: Vec<ProbeSession>,
    machine: Option<String>,
}
#[derive(Serialize)]
enum ProbeReply {
    FaceCompletion { rows: ProbeRows },
}
fn publish(root: &Scratch, port: u16, modern: bool) -> Vec<u8> {
    let bytes=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":COOKIE,"face_read_version":3,"face_completion":modern}).to_string().into_bytes();
    fs::write(root.0.join(".khor/endpoint.json"), &bytes).unwrap();
    bytes
}
fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    api: bool,
    line: &str,
) -> Result<Value, String> {
    if api {
        let raw = khor_gui_core::api::answer_on(
            rt.handle(),
            &root.0,
            None,
            "console_complete",
            json!({"line":line,"caret":line.encode_utf16().count()}),
        )?;
        return serde_json::from_str(&raw).map_err(|e| e.to_string());
    }
    rt.block_on(khor_gui_core::console_complete::complete(
        &root.0,
        line,
        line.encode_utf16().count(),
    ))
    .map(|v| serde_json::to_value(v).unwrap())
}
fn metadata(warm: bool, refuse: bool) {
    let rt = runtime();
    let root = Scratch::new();
    let held = if warm {
        drop(Node::open_hosting(root.0.clone(), "metadata-before", false).unwrap());
        Some(fence(&root))
    } else {
        None
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint = publish(&root, listener.local_addr().unwrap().port(), true);
    let owner = rt.spawn(async move {
        let mut actions = Vec::new();
        for _ in 0..4 {
            let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return actions;
            };
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let handoff: ProbeHandoff = proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, COOKIE);
            let ProbeOp::FaceCompletion {
                machines,
                sessions,
                home,
            } = handoff.op
            else {
                panic!("wrong published metadata request")
            };
            assert!(home.is_none() && machines != sessions);
            actions.push(json!({"machines":machines,"sessions":sessions,"home":home}));
            let reply = if refuse {
                proto::encode(&ipc::Reply::Refused {
                    why: REFUSAL.into(),
                })
                .unwrap()
            } else {
                let rows = ProbeRows {
                    devices: if machines {
                        vec![
                            ProbeDevice {
                                id: "a1".repeat(32),
                                name: "fixture-z".into(),
                            },
                            ProbeDevice {
                                id: "a2".repeat(32),
                                name: "fixture-a".into(),
                            },
                        ]
                    } else {
                        Vec::new()
                    },
                    sessions: if sessions {
                        vec![
                            ProbeSession {
                                id: "fixture-z".into(),
                                title: "Z 中🙂".into(),
                            },
                            ProbeSession {
                                id: "fixture-a".into(),
                                title: "A title".into(),
                            },
                        ]
                    } else {
                        Vec::new()
                    },
                    machine: None,
                };
                proto::encode(&ProbeReply::FaceCompletion { rows }).unwrap()
            };
            stream.write_all(&reply).await.unwrap();
            stream.shutdown().await.unwrap();
        }
        actions
    });
    let mut replies = Vec::new();
    let mut matched = true;
    for api in [false, true] {
        for sessions in [false, true] {
            let line = if sessions {
                "/attach fixture-"
            } else {
                "/ls fixture-"
            };
            let reply = answer(&rt, &root, api, line);
            matched &= if refuse {
                reply.as_ref().err().map(String::as_str) == Some(REFUSAL)
            } else {
                reply.as_ref().is_ok_and(|v| {
                    let choices = v["choices"].as_array().unwrap();
                    let ids: Vec<_> = choices
                        .iter()
                        .filter(|c| c["kind"] == if sessions { "session" } else { "machine" })
                        .map(|c| c["value"].as_str().unwrap())
                        .collect();
                    ids == ["fixture-z", "fixture-a"]
                        && (!sessions
                            || choices
                                .iter()
                                .any(|c| c["value"] == "fixture-z" && c["detail"] == "Z 中🙂"))
                })
            };
            replies.push(json!({"api":api,"sessions":sessions,"reply":reply}));
        }
    }
    let actions = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    root.observe(json!({"warm":warm,"refuse":refuse,"constructorFenceProved":warm,"identityExistedBefore":identity.is_some(),"identityKept":identity_kept,"endpointKept":endpoint_kept,"actualMetadataIpc":actions,"replies":replies,"matched":matched,"actualPairedNode":false}));
    drop(held);
    assert!(matched && identity_kept && endpoint_kept && actions.len() == 4);
}
#[test]
fn warm_published_metadata_completes_before_constructor_and_preserves_raw_reply_order() {
    metadata(true, false)
}
#[test]
fn fresh_published_metadata_preserves_definitive_refusal_without_identity() {
    metadata(false, true)
}
#[test]
fn existing_legacy_ls_still_completes_direct_api_and_external_paths_under_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    drop(Node::open_hosting(root.0.clone(), "legacy-completion", false).unwrap());
    let gate = fence(&root);
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    publish(&root, listener.local_addr().unwrap().port(), false);
    let task = rt.spawn(async move {
        let mut actions = Vec::new();
        for _ in 0..3 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ProbeHandoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let ProbeOp::Ls { machine, path } = h.op else {
                panic!("legacy path used metadata query")
            };
            assert_eq!(machine, "fixture-peer");
            assert_eq!(path, "/fixture");
            actions.push(json!({"machine":machine,"path":path}));
            let entries = vec![
                proto::DirEntry {
                    name: "dir with space".into(),
                    dir: true,
                    size: 0,
                    at_ms: 17,
                    from: None,
                    received_ms: None,
                },
                proto::DirEntry {
                    name: "different.txt".into(),
                    dir: false,
                    size: 9,
                    at_ms: 19,
                    from: None,
                    received_ms: None,
                },
            ];
            stream
                .write_all(
                    &proto::encode(&ipc::Reply::Dir {
                        path: "/fixture".into(),
                        entries,
                        truncated: false,
                    })
                    .unwrap(),
                )
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        actions
    });
    let line = "/ls fixture-peer \"/fixture/di";
    let mut replies = Vec::new();
    for api in [false, true] {
        replies.push(answer(&rt, &root, api, line).unwrap());
    }
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    replies.push(
        serde_json::to_value(
            rt.block_on(client.console_complete(line, line.encode_utf16().count()))
                .unwrap(),
        )
        .unwrap(),
    );
    let matched = replies.iter().all(|v| {
        v["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["value"] == "\"/fixture/dir with space/\"" && c["kind"] == "directory")
            && v["choices"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["kind"] != "file")
    });
    let actions = rt.block_on(task).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).unwrap() == identity;
    root.observe(json!({"legacyLsPositive":true,"constructorFenceProved":true,"actualOriginalLsIpc":actions,"replies":replies,"matched":matched,"identityKept":identity_kept}));
    drop(gate);
    assert!(matched && identity_kept && actions.len() == 3);
}

#[test]
fn external_path_completion_keeps_the_first_identity_between_home_and_listing() {
    let rt = runtime();
    let root = Scratch::new();
    let first = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let other = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let other_port = other.local_addr().unwrap().port();
    publish(&root, first.local_addr().unwrap().port(), false);
    let endpoint_path = root.0.join(".khor/endpoint.json");
    let (changed, change_seen) = tokio::sync::oneshot::channel();
    let first_owner=rt.spawn(async move{
        let mut changed=Some(changed);
        let mut actions=Vec::new();for index in 0..2{
            let Ok(Ok((mut stream,_)))=tokio::time::timeout(Duration::from_secs(3),first.accept()).await else{return actions};let mut bytes=Vec::new();(&mut stream).take(65536).read_to_end(&mut bytes).await.unwrap();let h:ProbeHandoff=proto::decode(&bytes).unwrap();assert_eq!(h.cookie,COOKIE);let ProbeOp::Ls{machine,path}=h.op else{panic!("path request changed operation")};assert_eq!(machine,"fixture-peer");assert_eq!(path,if index==0{""}else{"/right/home"});actions.push(path);
            if index==0{fs::write(&endpoint_path,json!({"id":"cd".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":other_port,"ipc_cookie":"fixture-other-owner","face_read_version":3}).to_string()).unwrap();changed.take().unwrap().send(()).unwrap();}
            let entries=if index==0{Vec::new()}else{vec![proto::DirEntry{name:"dir space".into(),dir:true,size:0,at_ms:1,from:None,received_ms:None}]};let reply=ipc::Reply::Dir{path:"/right/home".into(),entries,truncated:false};stream.write_all(&proto::encode(&reply).unwrap()).await.unwrap();stream.shutdown().await.unwrap();
        }actions
    });
    let other_owner = rt.spawn(async move {
        if change_seen.await.is_err() {
            return 0;
        }
        let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), other.accept()).await
        else {
            return 0;
        };
        let mut bytes = Vec::new();
        (&mut stream)
            .take(65536)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let h: ProbeHandoff = proto::decode(&bytes).unwrap();
        assert_eq!(h.cookie, "fixture-other-owner");
        let ProbeOp::Ls { machine, path } = h.op else {
            panic!("wrong second owner operation")
        };
        assert_eq!(machine, "fixture-peer");
        assert_eq!(path, "/right/home");
        let entries = vec![proto::DirEntry {
            name: "dir wrong".into(),
            dir: true,
            size: 0,
            at_ms: 1,
            from: None,
            received_ms: None,
        }];
        stream
            .write_all(
                &proto::encode(&ipc::Reply::Dir {
                    path: "/wrong/home".into(),
                    entries,
                    truncated: false,
                })
                .unwrap(),
            )
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        1
    });
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let line = "/ls fixture-peer ~/di";
    let reply = rt.block_on(client.console_complete(line, line.encode_utf16().count()));
    let first_requests = rt.block_on(first_owner).unwrap();
    let other_requests = rt.block_on(other_owner).unwrap();
    let matched = reply.as_ref().is_ok_and(|v| {
        v.choices
            .iter()
            .any(|c| c.value == "\"/right/home/dir space/\"")
    });
    let no_identity = !root.0.join(".khor/identity.key").exists();
    let changed =
        serde_json::from_slice::<Value>(&fs::read(root.0.join(".khor/endpoint.json")).unwrap())
            .unwrap()["id"]
            == "cd".repeat(32);
    root.observe(json!({"identityPin":true,"endpointIdentityActuallyChanged":changed,"reply":reply,"firstOwnerRequests":first_requests,"otherOwnerRequests":other_requests,"matched":matched,"noIdentity":no_identity,"actualPairedNode":false}));
    assert!(matched && changed && no_identity && first_requests.len() == 2 && other_requests == 0);
}

#[test]
fn actual_published_node_returns_its_raw_metadata_and_drop_route_under_constructor_fence() {
    use std::{sync::Arc, time::Instant};
    let rt = runtime();
    let root = Scratch::new();
    let seed = Node::open_hosting(root.0.clone(), "published-completion", true).unwrap();
    let first = seed
        .open_ephemeral(khor_core::kind::SHELL, "Raw Z 中🙂")
        .unwrap()
        .0;
    let second = seed
        .open_ephemeral(khor_core::kind::SHELL, "Raw A title")
        .unwrap()
        .0;
    let seed_identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    drop(seed);
    let node = Node::open_hosting(root.0.clone(), "published-completion", false).unwrap();
    assert!(!node.hosts());
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        seed_identity
    );
    let session_prefix = format!("{}/", khor_core::kind::SHELL);
    let (send, receive) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        send.send(node.clone())
            .unwrap_or_else(|_| panic!("ready receiver ended"));
        khor_node::face::WebStatus::Disabled
    }));
    let node: Arc<Node> = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let by = Instant::now() + Duration::from_secs(8);
    let endpoint = loop {
        if let Ok(bytes) = fs::read(root.0.join(".khor/endpoint.json")) {
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            if v["web"]["state"] == "disabled" {
                break v;
            }
        }
        assert!(Instant::now() < by, "final publication missing");
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(endpoint["face_completion"], true);
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let before = fs::read_to_string("/proc/self/stat").unwrap();
    let birth = before
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .nth(19)
        .unwrap()
        .to_owned();
    let expected_machines: Vec<_> = node
        .devices()
        .unwrap()
        .into_iter()
        .filter(|d| d.name == node.name())
        .map(|d| d.name)
        .collect();
    assert_eq!(expected_machines, vec![node.name().to_owned()]);
    let expected_sessions: Vec<_> = node
        .sessions()
        .unwrap()
        .into_iter()
        .filter(|v| v.session.id.0.starts_with(&session_prefix))
        .map(|v| (v.session.id.0, v.session.title))
        .collect();
    assert_eq!(expected_sessions.len(), 2);
    assert!(
        expected_sessions
            .iter()
            .any(|(id, title)| id == &first && title == "Raw Z 中🙂")
    );
    assert!(
        expected_sessions
            .iter()
            .any(|(id, title)| id == &second && title == "Raw A title")
    );
    let files = root.0.join("drop destination");
    fs::create_dir(&files).unwrap();
    fs::create_dir(files.join("dir with space")).unwrap();
    let files = files.canonicalize().unwrap();
    let held = fence(&root);
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let mut observations = Vec::new();
    for mode in 0..3 {
        for line in [
            format!("/ls {}", node.name()),
            format!("/attach {session_prefix}"),
            format!(
                "/drop --to {} --into \"{}/dir",
                expected_sessions[0].0,
                files.display()
            ),
        ] {
            let reply = if mode < 2 {
                answer(&rt, &root, mode == 1, &line).unwrap()
            } else {
                serde_json::to_value(
                    rt.block_on(client.console_complete(&line, line.encode_utf16().count()))
                        .unwrap(),
                )
                .unwrap()
            };
            let choices = reply["choices"].as_array().unwrap();
            if line.starts_with("/ls ") {
                let values: Vec<_> = choices
                    .iter()
                    .filter(|c| c["kind"] == "machine")
                    .map(|c| c["value"].as_str().unwrap().to_owned())
                    .collect();
                assert_eq!(values, expected_machines);
            } else if line.starts_with("/attach ") {
                let values: Vec<_> = choices
                    .iter()
                    .filter(|c| c["kind"] == "session")
                    .map(|c| {
                        (
                            c["value"].as_str().unwrap().to_owned(),
                            c["detail"].as_str().unwrap().to_owned(),
                        )
                    })
                    .collect();
                assert_eq!(values, expected_sessions);
            } else {
                assert!(choices.iter().any(|c| c["value"]
                    == format!("\"{}/dir with space/\"", files.display())
                    && c["kind"] == "directory"));
            }
            observations.push(json!({"mode":mode,"line":line,"reply":reply}));
        }
    }
    let after = fs::read_to_string("/proc/self/stat").unwrap();
    let birth_kept = after
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .nth(19)
        .unwrap()
        == birth;
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).unwrap() == identity;
    root.observe(json!({"actualPublishedNode":true,"advertisedMetadataCapability":true,"constructorFenceProved":true,"actualNodeNonhosting":!node.hosts(),"expectedRawMachineOrder":expected_machines,"expectedRawSessionOrderAndTitles":expected_sessions,"calls":observations,"identityKept":identity_kept,"nodePid":std::process::id(),"nodeBirthKept":birth_kept,"actualPairedNode":false}));
    drop(held);
    assert_eq!(
        rt.block_on(khor_node::link::stop_serving(&root.0)).unwrap(),
        khor_node::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(server).unwrap().unwrap();
    assert!(identity_kept && birth_kept);
}

#[test]
fn accepted_metadata_with_a_lost_reply_never_replays_or_initializes_identity() {
    let rt = runtime();
    let mut observations = Vec::new();
    for api in [false, true] {
        let root = Scratch::new();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        publish(&root, listener.local_addr().unwrap().port(), true);
        let owner = rt.spawn(async move {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ProbeHandoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let ProbeOp::FaceCompletion {
                machines,
                sessions,
                home,
            } = h.op
            else {
                panic!("wrong accepted request")
            };
            assert!(machines && !sessions && home.is_none());
            drop(stream);
            match tokio::time::timeout(Duration::from_millis(750), listener.accept()).await {
                Ok(Ok(_)) => 2,
                _ => 1,
            }
        });
        let reply = answer(&rt, &root, api, "/ls fixture-");
        let requests = rt.block_on(owner).unwrap();
        let no_identity = !root.0.join(".khor/identity.key").exists();
        let record = json!({"lostReplyAfterAcceptedMetadata":true,"api":api,"reply":reply,"requests":requests,"noIdentity":no_identity});
        root.observe(record.clone());
        observations.push(record);
        assert!(reply.is_err() && requests == 1 && no_identity);
    }
    assert_eq!(observations.len(), 2);
}

#[test]
fn external_missing_or_old_metadata_owner_refuses_cold_replay_but_explicit_root_keeps_legacy() {
    let rt = runtime();
    let root = Scratch::new();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let missing = rt.block_on(client.console_complete("/ls fixture-", 12));
    assert_eq!(
        missing.as_ref().err().map(String::as_str),
        Some(khor_catalog::msg::app_node_stopped())
    );
    publish(&root, 9, false);
    let old = rt.block_on(client.console_complete("/ls fixture-", 12));
    assert!(
        old.as_ref()
            .err()
            .is_some_and(|why| why.contains("completion metadata"))
    );
    let no_identity_after_foreground = !root.0.join(".khor/identity.key").exists();
    assert!(no_identity_after_foreground);
    let pure = rt.block_on(client.console_complete("/dev", 4)).unwrap();
    assert!(pure.choices.iter().any(|c| c.value == "/devices"));
    let legacy = answer(&rt, &root, false, "/ls fixture-");
    let cold_identity_created = root.0.join(".khor/identity.key").is_file();
    assert!(legacy.is_ok() && cold_identity_created);
    root.observe(json!({"foregroundLegacyGuard":true,"missing":missing,"oldMetadataRefusal":old,"noIdentityAfterForeground":no_identity_after_foreground,"pureGrammar":pure,"explicitRootLegacy":legacy,"coldIdentityCreatedOnlyByExplicitRoot":cold_identity_created,"oldNodeMetadataCompatibilityComplete":false}));
}
