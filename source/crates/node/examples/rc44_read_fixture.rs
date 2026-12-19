//! Remote acceptance fixture only. Every mutation requires a marker created
//! in a fresh, isolated directory; this never reads the user's vendor homes.
use khor_node::{Node, SessionId};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SCOPE: &str = "rc44-isolated-read-fixture-v1";

fn checked_root(raw: &str) -> Result<PathBuf, String> {
    let root = PathBuf::from(raw)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let marker: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("rc44-fixture.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let declared = marker["root"].as_str().ok_or("missing fixture root")?;
    if marker["scope"] != SCOPE
        || Path::new(declared)
            .canonicalize()
            .map_err(|e| e.to_string())?
            != root
    {
        return Err("not an owned RC44 isolated fixture".into());
    }
    if std::env::home_dir()
        .and_then(|home| home.canonicalize().ok())
        .as_ref()
        == Some(&root)
    {
        return Err("refusing an account home".into());
    }
    Ok(root)
}

fn emit(value: serde_json::Value) {
    println!("{value}");
    let _ = std::io::stdout().flush();
}

fn instance(root: &Path) -> Result<String, String> {
    let marker: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("rc44-fixture.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let instance = marker["instance"]
        .as_str()
        .ok_or("missing fixture instance")?;
    if instance.len() != 8 || !instance.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid fixture instance".into());
    }
    Ok(instance.to_owned())
}

fn seed(root: &Path, count: usize) -> Result<(), String> {
    if root.join(".khor").exists() || count == 0 || count > 1000 {
        return Err("fixture must be fresh; count 1..1000".into());
    }
    let instance = instance(root)?;
    let node = Node::open_hosting(root.to_path_buf(), "rc44-fixture", false)?;
    let live = khor_node::live::LiveKind::new(root.to_path_buf(), node.device());
    let mut roster = khor_sync::store::load_pile::<khor_sync::roster::RosterDoc>(
        &khor_sync::roster::roster_dir(root),
        khor_sync::chat::ChatDoc::fresh_peer(),
    )?;
    for index in 0..count {
        let id = SessionId(format!("shell/rc44-{instance}-{index:04}"));
        let category = match index {
            0..106 => "codex",
            106..108 => "claude",
            _ => "dsh",
        };
        live.register(
            &id,
            khor_core::kind::SHELL,
            &format!("Fixture {index:04}"),
            None,
            Some(category),
        )?;
        live.record_exit(&id, 0)?;
        roster.doc.put(&id.0, khor_sync::roster::Entry::New)?;
        let revision = khor_node::DraftRevision {
            id: format!("fixture-start-{index}"),
            key: format!("term:{}", id.0),
            text: "Synthetic unsent fixture".into(),
            at_ms: 1,
        };
        node.edit_session_draft(&revision, &[])?;
    }
    roster.store.flush(&roster.doc)?;
    let rows = node.sessions_arranged(khor_node::list::Arrange::Recent)?;
    emit(
        serde_json::json!({"scope":SCOPE,"seeded":count,"listed":rows.len(),"drafts":node.session_drafts()?.len(),"provider_history":false}),
    );
    Ok(())
}

fn draft(root: &Path, sequence: u64) -> Result<(), String> {
    let node = Node::open_foreground(root.to_path_buf())?;
    let key = format!("term:shell/rc44-{}-0000", instance(root)?);
    let parents = node
        .session_drafts()?
        .into_iter()
        .filter(|row| row.key == key)
        .map(|row| row.id)
        .collect::<Vec<_>>();
    let revision = khor_node::DraftRevision {
        id: format!("fixture-write-{sequence}"),
        key,
        text: format!("Synthetic revision {sequence}"),
        at_ms: sequence + 2,
    };
    let rows = node.edit_session_draft(&revision, &parents)?;
    emit(
        serde_json::json!({"scope":SCOPE,"sequence":sequence,"drafts":rows.len(),"confirmed":rows.iter().any(|row| row.id == revision.id)}),
    );
    Ok(())
}

fn hold(root: &Path) -> Result<(), String> {
    let path = root.join(".khor/trust-mutation/gate");
    let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() != 0 {
        return Err("invalid fixture trust gate".into());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(_) => return Err("fixture trust gate unavailable".into()),
        }
    }
    emit(serde_json::json!({"scope":SCOPE,"lock":"held","seconds":22}));
    std::thread::sleep(Duration::from_secs(22));
    drop(file);
    emit(serde_json::json!({"scope":SCOPE,"lock":"released"}));
    Ok(())
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let run = || -> Result<(), String> {
        let root = checked_root(
            args.get(1)
                .ok_or("usage: rc44_read_fixture init|draft|hold ROOT [count|sequence]")?,
        )?;
        match args.first().map(String::as_str) {
            Some("init") => seed(
                &root,
                args.get(2)
                    .map(|s| s.parse::<usize>())
                    .transpose()
                    .map_err(|e| e.to_string())?
                    .unwrap_or(139),
            ),
            Some("draft") => draft(
                &root,
                args.get(2)
                    .ok_or("missing sequence")?
                    .parse::<u64>()
                    .map_err(|e| e.to_string())?,
            ),
            Some("hold") => hold(&root),
            _ => Err("expected init, draft or hold".into()),
        }
    };
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
