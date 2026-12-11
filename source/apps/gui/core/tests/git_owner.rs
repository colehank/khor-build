//! Git front ends must keep the selected resident, original queries and DTOs.
#![cfg(target_os = "linux")]
use khor_node::{
    Node,
    git::{GitAnswer, GitAsk, GitExploreQuery},
    ipc, proto,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const COOKIE: &str = "fixture-only-git-owner";
const MACHINE: &str = "fixture-git-peer";
const REFUSAL: &str = "fixture definitive git refusal";
#[derive(Clone)]
struct Case {
    cmd: &'static str,
    args: Value,
}
fn cases(machine: &str, dir: &str, path: &str, local: bool) -> Vec<Case> {
    let mut cases = Vec::new();
    for cmd in [
        "git_status",
        "checkout",
        "git_diff",
        "git_log",
        "git_history",
        "git_explore",
        "git_branches",
        "git_blame",
        "git_show",
        "git_commit",
    ] {
        cases.push(Case {cmd,args:json!({"machine":machine,"dir":dir,"path":path,"rev":"HEAD","cursor":if local {Value::Null}else{json!("cursor token")},"limit":17,"reference":null,"snapshot":null,"query":{"kind":"references"}})});
    }
    let mut branch = cases[4].clone();
    branch.args["reference"] = json!("HEAD");
    cases.push(branch.clone());
    branch.args["snapshot"] = json!("HEAD");
    branch.args["reference"] = json!("ignored branch");
    cases.push(branch);
    cases
}
fn text<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap()
}
fn optional<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args[name].as_str()
}
fn call(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    api: bool,
    c: &Case,
) -> Result<Value, String> {
    if api {
        return khor_gui_core::api::answer_on(rt.handle(), &root.0, node, c.cmd, c.args.clone())
            .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()));
    }
    assert!(node.is_none());
    let a = &c.args;
    let m = text(a, "machine");
    rt.block_on(async {
        match c.cmd {
            "git_status" => khor_gui_core::git::status(&root.0, m, text(a, "dir"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "checkout" => khor_gui_core::git::checkout(&root.0, m, text(a, "dir"))
                .await
                .map(|v| json!(v)),
            "git_diff" => khor_gui_core::git::diff(&root.0, m, text(a, "path"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "git_log" => khor_gui_core::git::log(&root.0, m, text(a, "path"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "git_history" => khor_gui_core::git::history(
                &root.0,
                m,
                text(a, "dir"),
                optional(a, "cursor"),
                17,
                optional(a, "reference"),
                optional(a, "snapshot"),
            )
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
            "git_explore" => {
                khor_gui_core::git::explore(&root.0, m, text(a, "dir"), GitExploreQuery::References)
                    .await
                    .map(|v| serde_json::to_value(v).unwrap())
            }
            "git_branches" => khor_gui_core::git::branches(&root.0, m, text(a, "dir"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "git_blame" => khor_gui_core::git::blame(&root.0, m, text(a, "path"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "git_show" => khor_gui_core::git::show(&root.0, m, text(a, "path"), text(a, "rev"))
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "git_commit" => {
                khor_gui_core::git::commit_show(&root.0, m, text(a, "dir"), text(a, "rev"))
                    .await
                    .map(|v| serde_json::to_value(v).unwrap())
            }
            _ => unreachable!(),
        }
    })
}
fn wire(c: &Case) -> (ipc::Op, ipc::Reply, Value) {
    let a = &c.args;
    let machine = text(a, "machine").to_owned();
    let hunk = json!({"at":0,"lines":0,"was":["old","中"]});
    let commit = json!({"id":"f".repeat(40),"author":"fixture author","when_ms":1234567890_i64,"subject":"fixture subject","body":"body\ntrailers"});
    if c.cmd == "git_status" {
        return (
            ipc::Op::GitStatusOn {
                machine,
                root: text(a, "dir").into(),
            },
            ipc::Reply::GitStatus {
                branch: "fixture-branch".into(),
                rows: vec![("a b/工".into(), "R".into())],
                more: true,
                ahead: 3,
                behind: 7,
                fetched_ms: 1234567890,
            },
            json!({"branch":"fixture-branch","rows":[{"path":"a b/工","mark":"R"}],"more":true,"ahead":3,"behind":7,"fetched_ms":1234567890_i64}),
        );
    }
    if c.cmd == "git_diff" {
        return (
            ipc::Op::GitDiffOn {
                machine,
                path: text(a, "path").into(),
            },
            ipc::Reply::GitDiff {
                hunks: vec![serde_json::from_value(hunk.clone()).unwrap()],
                more: true,
            },
            json!({"hunks":[hunk],"more":true}),
        );
    }
    if c.cmd == "checkout" {
        return (
            ipc::Op::CheckoutOn {
                machine,
                path: text(a, "dir").into(),
            },
            ipc::Reply::Checkout { yes: true },
            json!(true),
        );
    }
    let (ask, answer, expected) = match c.cmd {
        "git_log" => (
            GitAsk::Log {
                path: text(a, "path").into(),
                limit: 200,
            },
            json!({"Log":{"commits":[commit.clone()],"more":true}}),
            json!({"commits":[commit.clone()],"more":true}),
        ),
        "git_branches" => (
            GitAsk::Branches {
                dir: text(a, "dir").into(),
            },
            json!({"Branches":{"current":"fixture-branch","refs":["main","工/branch"],"more":true}}),
            json!({"current":"fixture-branch","refs":["main","工/branch"],"more":true}),
        ),
        "git_explore" => (
            GitAsk::Explore {
                dir: text(a, "dir").into(),
                query: GitExploreQuery::References,
            },
            json!({"Explore":{"result":{"kind":"references","current":"fixture-branch","refs":["main"],"more":true}}}),
            json!({"kind":"references","current":"fixture-branch","refs":["main"],"more":true}),
        ),
        "git_blame" => {
            let v = json!({"commits":[commit.clone()],"runs":[{"start":0,"len":2,"commit":0}]});
            (
                GitAsk::Blame {
                    path: text(a, "path").into(),
                },
                json!({"Blame":v.clone()}),
                v,
            )
        }
        "git_show" => (
            GitAsk::Show {
                path: text(a, "path").into(),
                rev: text(a, "rev").into(),
            },
            json!({"Show":{"text":"old\n中\n","cut":true,"hunks":[hunk.clone()],"more":true}}),
            json!({"text":"old\n中\n","cut":true,"diff":{"hunks":[hunk.clone()],"more":true}}),
        ),
        "git_commit" => {
            let v = json!({"commit":commit.clone(),"files":[{"path":"new","from":"old","status":"R","added":3,"removed":2,"binary":false,"big":false,"capped":true,"before":"前\n","after":"后\n"}],"total":5,"more":true});
            (
                GitAsk::Commit {
                    root: text(a, "dir").into(),
                    rev: text(a, "rev").into(),
                },
                json!({"Commit":v.clone()}),
                v,
            )
        }
        "git_history" => {
            let dir = text(a, "dir").to_owned();
            let cursor = optional(a, "cursor").map(str::to_owned);
            let q = match (optional(a, "snapshot"), optional(a, "reference")) {
                (Some(commit), _) => GitAsk::SnapshotLog {
                    dir,
                    commit: commit.into(),
                    cursor,
                    limit: 17,
                },
                (None, Some(reference)) => GitAsk::BranchLog {
                    dir,
                    reference: reference.into(),
                    cursor,
                    limit: 17,
                },
                _ => GitAsk::RepositoryLog {
                    dir,
                    cursor,
                    limit: 17,
                },
            };
            let v = json!({"head":"f".repeat(40),"commits":[{"id":"e".repeat(40),"author":"作者","when_ms":1234567890_i64,"subject":"标题","cut":true}],"next":"opaque next"});
            (q, json!({"RepositoryLog":v.clone()}), v)
        }
        _ => unreachable!(),
    };
    let answer: GitAnswer = serde_json::from_value(answer).unwrap();
    (
        ipc::Op::GitOn { machine, ask },
        ipc::Reply::Git { answer },
        expected,
    )
}
fn published(warm: bool, refuse: bool) {
    let root = Scratch::new();
    let rt = runtime();
    let held = if warm {
        drop(Node::open_hosting(root.0.clone(), "git-client", false).unwrap());
        Some(fence(&root))
    } else {
        None
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE}).to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let selected = cases(
        MACHINE,
        "/fixture checkout/工",
        "/fixture checkout/工/a b",
        false,
    );
    let sent = selected.clone();
    let owner = rt.spawn(async move {
        let mut actions = Vec::new();
        for c in sent.iter().cycle().take(sent.len() * 2) {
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
            let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, COOKIE);
            let (expected, reply, _) = wire(c);
            assert_eq!(
                serde_json::to_value(&handoff.op).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            actions.push(c.cmd);
            let reply = if refuse {
                ipc::Reply::Refused {
                    why: REFUSAL.into(),
                }
            } else {
                reply
            };
            stream
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err(),
            "dispatched query replayed"
        );
        actions
    });
    let mut matched = true;
    let mut replies = Vec::new();
    for api in [false, true] {
        for c in &selected {
            let reply = call(&rt, &root, None, api, c);
            let expected = if refuse {
                Err(REFUSAL.to_owned())
            } else {
                Ok(wire(c).2)
            };
            matched &= reply == expected;
            replies.push(json!({"api":api,"command":c.cmd,"reply":reply}));
        }
    }
    let actions = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    root.observe(json!({"warm":warm,"refuse":refuse,"constructorFenceProved":held.is_some(),"actions":actions,"replies":replies,"matched":matched,"identityKept":identity_kept,"endpointKept":endpoint_kept}));
    assert!(matched && identity_kept && endpoint_kept);
    assert_eq!(actions.len(), 24);
}
#[test]
fn warm_git_core_and_api_use_published_owner_before_constructor() {
    published(true, false)
}
#[test]
fn fresh_git_core_and_api_do_not_create_identity() {
    published(false, false)
}
#[test]
fn git_definitive_refusal_is_not_a_clean_checkout_or_a_replay() {
    published(false, true)
}

struct Repo {
    _root: Scratch,
    dir: String,
    file: String,
    head: String,
}
impl Repo {
    fn new() -> Self {
        let root = Scratch::new();
        let dir = root.0.join("checkout");
        fs::create_dir(&dir).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .current_dir(&dir)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
                .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git fixture failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["symbolic-ref", "HEAD", "refs/heads/fixture-branch"]);
        fs::write(dir.join("a.txt"), "old\n中\n").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "fixture subject\n\nbody"]);
        let head = git(&["rev-parse", "HEAD"]);
        fs::write(dir.join("a.txt"), "new\n中\n").unwrap();
        Self {
            head,
            file: dir.join("a.txt").to_str().unwrap().into(),
            dir: dir.to_str().unwrap().into(),
            _root: root,
        }
    }

    fn cases(&self, machine: &str) -> Vec<Case> {
        let mut selected = cases(machine, &self.dir, &self.file, true);
        for c in &mut selected {
            // Show and Commit take a complete object id, as the real history UI supplies.
            c.args["rev"] = json!(self.head);
            if c.args["snapshot"].is_string() {
                c.args["snapshot"] = json!(self.head);
            } else if c.args["reference"].is_string() {
                c.args["reference"] = json!("refs/heads/fixture-branch");
            }
        }
        selected
    }
}
fn local_matches(c: &Case, v: &Value) -> bool {
    match c.cmd {
        "checkout" => *v == json!(true),
        "git_status" => {
            v["branch"] == "fixture-branch"
                && v["rows"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|r| r["path"] == "a.txt" && r["mark"] == "M"))
        }
        "git_diff" => v["hunks"][0]["was"] == json!(["old"]),
        "git_log" => v["commits"][0]["subject"] == "fixture subject",
        "git_history" => v["commits"][0]["subject"] == "fixture subject" && v["next"].is_null(),
        "git_explore" => v["kind"] == "references",
        "git_branches" => v["current"] == "refs/heads/fixture-branch",
        "git_blame" => v["commits"][0]["subject"] == "fixture subject" && v["runs"][0]["len"] == 2,
        "git_show" => v["text"] == "old\n中\n" && v["cut"] == false,
        "git_commit" => {
            v["commit"]["subject"] == "fixture subject" && v["files"][0]["after"] == "old\n中\n"
        }
        _ => false,
    }
}
fn owned(closed: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let repo = Repo::new();
    let caller = Scratch::new();
    drop(Node::open_hosting(caller.0.clone(), "different-git-caller", false).unwrap());
    let held = fence(&caller);
    let identity = fs::read(caller.0.join(".khor/identity.key")).unwrap();
    if closed {
        served.close(&rt);
    }
    let mut matched = true;
    let mut replies = Vec::new();
    for c in repo.cases("") {
        let reply = call(&rt, &caller, Some(&served.node), true, &c);
        matched &= if closed {
            reply.as_ref().err().map(String::as_str) == Some(khor_catalog::msg::reach_needs_serve())
        } else {
            reply.as_ref().is_ok_and(|v| local_matches(&c, v))
        };
        replies.push(json!({"command":c.cmd,"reply":reply}));
    }
    let identity_kept = fs::read(caller.0.join(".khor/identity.key")).unwrap() == identity;
    caller.observe(json!({"actualServeReady":true,"closed":closed,"differentCallerRoot":caller.0!=served.root.0,"endpointRemoved":true,"constructorFenceProved":true,"matched":matched,"identityKept":identity_kept,"replies":replies}));
    drop(held);
    if !closed {
        served.close(&rt);
    }
    assert!(matched && identity_kept);
}
#[test]
fn git_api_borrows_actual_ready_arc_and_reads_real_checkout_without_metadata() {
    owned(false)
}
#[test]
fn git_api_refuses_ended_arc_without_reopening_caller() {
    owned(true)
}
#[test]
fn explicit_root_only_git_queries_keep_original_cold_checkout_path() {
    let root = Scratch::new();
    let rt = runtime();
    let repo = Repo::new();
    let mut matched = true;
    let mut replies = Vec::new();
    for c in repo.cases("") {
        let reply = call(&rt, &root, None, false, &c);
        let correct = reply.as_ref().is_ok_and(|v| local_matches(&c, v));
        matched &= correct;
        replies.push(json!({"command":c.cmd,"rev":c.args["rev"],"correct":correct,"reply":reply}));
    }
    let created = root.0.join(".khor/identity.key").is_file();
    root.observe(json!({"matched":matched,"coldIdentityCreated":created,"endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),"replies":replies}));
    assert!(matched && created);
}
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-git-owner-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&path, &path.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            path.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(path)
    }
    fn observe(&self, v: Value) {
        fs::write(self.0.join("observed.json"), v.to_string()).unwrap();
        eprintln!("GIT_OWNER {} {v}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained git owner fixture: {}", self.0.display());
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
struct Served {
    root: Scratch,
    node: Arc<Node>,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        let node = Node::open_hosting(root.0.clone(), "owned-git", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let endpoint_path = root.0.join(".khor/endpoint.json");
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(bytes) = fs::read(&endpoint_path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final owner publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        fs::remove_file(endpoint_path).unwrap();
        Self {
            root,
            node,
            endpoint,
            server: Some(server),
        }
    }
    fn close(&mut self, rt: &tokio::runtime::Runtime) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        assert_eq!(
            rt.block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        rt.block_on(self.server.take().unwrap()).unwrap().unwrap();
    }
}

async fn foreground_call(
    client: &khor_gui_core::client::Client,
    c: &Case,
) -> Result<Value, String> {
    let a = &c.args;
    let m = text(a, "machine");
    match c.cmd {
        "git_status" => client
            .git_status(m, text(a, "dir"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "checkout" => client.checkout(m, text(a, "dir")).await.map(|v| json!(v)),
        "git_diff" => client
            .git_diff(m, text(a, "path"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_log" => client
            .git_log(m, text(a, "path"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_history" => client
            .git_history(
                m,
                text(a, "dir"),
                optional(a, "cursor"),
                17,
                optional(a, "reference"),
                optional(a, "snapshot"),
            )
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_explore" => client
            .git_explore(m, text(a, "dir"), GitExploreQuery::References)
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_branches" => client
            .git_branches(m, text(a, "dir"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_blame" => client
            .git_blame(m, text(a, "path"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_show" => client
            .git_show(m, text(a, "path"), text(a, "rev"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        "git_commit" => client
            .git_commit(m, text(a, "dir"), text(a, "rev"))
            .await
            .map(|v| serde_json::to_value(v).unwrap()),
        _ => unreachable!(),
    }
}
#[test]
fn foreground_git_starting_stopped_and_absent_external_owner_cannot_initialize_identity() {
    let root = Scratch::new();
    let rt = runtime();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    let selected = cases("", "/unused", "/unused/file", false);
    for stopped in [false, true] {
        if stopped {
            startup.finished(Ok(()));
        }
        let expected = if stopped {
            khor_catalog::msg::app_node_stopped()
        } else {
            khor_catalog::msg::app_node_starting()
        };
        for c in &selected {
            assert_eq!(
                rt.block_on(foreground_call(&client, c)).err().as_deref(),
                Some(expected)
            );
        }
    }
    let (external, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    for c in &selected {
        assert_eq!(
            rt.block_on(foreground_call(&external, c)).err().as_deref(),
            Some(khor_catalog::msg::app_node_stopped())
        );
    }
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"startingRefusals":12,"stoppedRefusals":12,"absentExternalRefusals":12,"identityAbsent":true}));
}
#[test]
fn foreground_git_uses_actual_ready_arc_and_releases_ended_node() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let repo = Repo::new();
    let (client, startup) = khor_gui_core::client::Client::starting(served.root.0.clone());
    startup.ready(&served.node).unwrap();
    let held = fence(&served.root);
    let selected = repo.cases("");
    for c in &selected {
        let reply = rt.block_on(foreground_call(&client, c)).unwrap();
        assert!(local_matches(c, &reply), "{} {reply}", c.cmd);
    }
    assert!(!served.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    served.close(&rt);
    for c in &selected {
        assert_eq!(
            rt.block_on(foreground_call(&client, c)).err().as_deref(),
            Some(khor_catalog::msg::reach_needs_serve())
        );
    }
    startup.finished(Ok(()));
    let weak = Arc::downgrade(&served.node);
    drop(served);
    drop(rt);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "foreground client retained ended Node"
    );
    assert!(client.node().is_err());
}
fn table_files(root: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &std::path::Path, path: &std::path::Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in fs::read_dir(path).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out)
            } else if p.is_file() {
                out.push((p.strip_prefix(root).unwrap().into(), fs::read(p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
#[test]
fn empty_git_machine_uses_readonly_legacy_owner_snapshot_and_never_repairs_missing_table() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Node::open_hosting(root.0.clone(), "snapshot-git-owner", false).unwrap();
    let canonical = node.name().to_owned();
    let id = node.device_str().to_owned();
    drop(node);
    let held = fence(&root);
    let constructor_refusal = Node::try_open(root.0.clone()).err().unwrap();
    let dir = khor_sync::devices::devices_dir(&root.0);
    let original = table_files(&dir);
    assert!(!original.is_empty());
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint=json!({"id":id,"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE}).to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let selected = cases(
        "",
        "/fixture checkout/工",
        "/fixture checkout/工/a b",
        false,
    );
    let mut sent = selected.clone();
    for c in &mut sent {
        c.args["machine"] = json!(canonical);
    }
    let owner = rt.spawn(async move {
        let mut calls = 0;
        for c in sent.iter().cycle().take(24) {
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
            let h: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let (expected, reply, _) = wire(c);
            assert_eq!(
                serde_json::to_value(h.op).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            stream
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
            calls += 1;
        }
        calls
    });
    for api in [false, true] {
        for c in &selected {
            assert_eq!(call(&rt, &root, None, api, c), Ok(wire(c).2));
        }
    }
    let calls = rt.block_on(owner).unwrap();
    assert_eq!(calls, 24);
    assert_eq!(table_files(&dir), original);
    let saved = dir.with_extension("fixture-saved");
    assert!(!saved.exists());
    fs::rename(&dir, &saved).unwrap();
    let refused = call(&rt, &root, None, true, &selected[0]).unwrap_err();
    assert_ne!(refused, constructor_refusal);
    assert!(!dir.exists(), "missing table was initialized or repaired");
    fs::rename(&saved, &dir).unwrap();
    assert_eq!(table_files(&dir), original);
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    root.observe(json!({"actualDeviceSnapshot":true,"canonicalOwner":canonical,"calls":calls,"identityKept":true,"deviceFilesKept":true,"missingTableRefusedWithoutConstructorOrRepair":true}));
    drop(held);
}
