//! Stdio history reader for frozen, private Lab snapshots. It exposes only the
//! shared history read APIs; it never attaches, resumes or prompts an agent.
use khor_core::{ObservationNamespace, SessionId};
use khor_gui_core::chat;
use khor_node::{
    Node,
    session_content::{ContentReference, ReadBinding},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
};

async fn read(
    root: &Path,
    node: &Node,
    binding: &ReadBinding,
    operation: &str,
    body: &Value,
) -> Result<Value, String> {
    let id = &binding.view().0;
    let encoded = binding.encode()?;
    let key = body["requestKey"].as_str().unwrap_or("");
    let cursor = body["cursor"]
        .as_str()
        .filter(|value| *value != "snapshot-tail");
    Ok(match operation {
        "session_configuration" => {
            khor_node::session_content::read_bound_configuration(root, node.device(), binding)?
                .unwrap_or(Value::Null)
        }
        "history_begin" => json!(node.content_begin(binding).await?),
        "history_cancel" => {
            node.content_cancel(binding, key).await?;
            Value::Null
        }
        "history_page" => json!(
            chat::history_page(
                root,
                id,
                &encoded,
                cursor,
                body["newer"].as_bool().unwrap_or(false),
                key
            )
            .await?
        ),
        "history_turns" => json!(
            chat::history_turns(root, id, &encoded, cursor, body["before"].as_str(), key).await?
        ),
        "history_activity" => json!(
            chat::history_activity(
                root,
                id,
                &encoded,
                cursor.ok_or("missing cursor")?,
                serde_json::from_value(body["query"].clone())
                    .map_err(|error| format!("invalid activity query: {error}"))?,
                key
            )
            .await?
        ),
        "history_seek" => json!(
            chat::history_seek(
                root,
                id,
                &encoded,
                cursor.ok_or("missing cursor")?,
                body["fraction"].as_f64().ok_or("missing fraction")?,
                key
            )
            .await?
        ),
        "history_record" => json!(
            chat::history_record(
                root,
                id,
                &encoded,
                cursor.ok_or("missing cursor")?,
                body["from"].as_u64().ok_or("missing offset")?,
                key
            )
            .await?
        ),
        "history_projection" => json!(
            chat::history_projection(
                root,
                id,
                &encoded,
                key,
                cursor.ok_or("missing cursor")?,
                body["start"].as_u64().ok_or("missing start")?,
                body["end"].as_u64().ok_or("missing end")?,
                body["scaffold"].as_str().map(str::to_owned)
            )
            .await?
        ),
        _ => return Err("unsupported snapshot read operation".into()),
    })
}

fn prepare() -> Result<(PathBuf, Node, ReadBinding), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 5 {
        return Err("usage: lab_history <isolated-root> <frozen-jsonl> <view-id> <codex|claude> <native-id>".into());
    }
    let root = PathBuf::from(&args[0]);
    let source = PathBuf::from(&args[1])
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let id = args[2].to_str().ok_or("invalid view id")?;
    let agent = args[3].to_str().ok_or("invalid provider")?;
    let native = args[4].to_str().ok_or("invalid native id")?;
    if !root.is_absolute()
        || !matches!(agent, "codex" | "claude")
        || native.is_empty()
        || native.len() > 128
        || !native
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("invalid isolated snapshot reference".into());
    }
    let metadata = source.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || !metadata.permissions().readonly() {
        return Err("snapshot input must be a sealed read-only file".into());
    }
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    if Node::root_from_env()
        .canonicalize()
        .is_ok_and(|home| home == root)
    {
        return Err("Lab history cannot use the production store".into());
    }
    let destination = if agent == "claude" {
        root.join(".claude/projects/snapshot")
            .join(format!("{native}.jsonl"))
    } else {
        root.join(".codex/sessions/snapshot")
            .join(format!("rollout-lab-{native}.jsonl"))
    };
    fs::create_dir_all(destination.parent().ok_or("missing snapshot parent")?)
        .map_err(|error| error.to_string())?;
    if !destination.exists() {
        fs::hard_link(&source, &destination)
            .or_else(|_| fs::copy(&source, &destination).map(|_| ()))
            .map_err(|error| error.to_string())?;
    }
    let node = Node::open_as(root.clone(), "readonly-snapshot")?;
    let binding = ReadBinding::new(
        SessionId(id.into()),
        ContentReference {
            home: node.device(),
            namespace: ObservationNamespace::Native,
            agent: agent.into(),
            native_id: native.into(),
        },
    )?;
    Ok((root, node, binding))
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let (root, node, binding) = prepare()?;
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.len() > 512 * 1024 {
            return Err("snapshot request exceeds its byte budget".into());
        }
        let request: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
        let result = read(
            &root,
            &node,
            &binding,
            request["op"].as_str().unwrap_or(""),
            &request["body"],
        )
        .await;
        println!(
            "{}",
            match result {
                Ok(value) => json!({"seq":request["seq"],"ok":value}),
                Err(error) => json!({"seq":request["seq"],"error":error}),
            }
        );
    }
    Ok(())
}
