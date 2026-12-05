//! A machine's VS Code, shaped for the screen (工作区批5): on a
//! workspace's directory from the open workspace, or on no folder at all
//! from the machine page (2026-09-30, 「打开这台机器的 VS Code，不指定
//! 目录」).
//!
//! Every judgment — whether a machine has an editor, whether one is
//! already running, how the pipe in front of it is held — is made in
//! the node (`khor_node::code`, `Node::code_open`). This layer renames
//! fields for TS and decides nothing.
//!
//! **The consent is not here either, and that is deliberate.** Whether
//! a person has agreed to fetch 640 MB from Microsoft and accept their
//! server licence is a fact about that person, remembered by the face
//! that asked (`components/CodeWindow`). A data layer that carried it
//! would be a second place for the answer to live, and the one that
//! forgot would be the one that launched.

use std::path::Path;

use khor_node::{CodeClient, Node};
use serde::Serialize;
use ts_rs::TS;

/// Where a machine's VS Code can be reached from **this** machine.
#[derive(Debug, Clone, Serialize, TS)]
pub struct CodeAt {
    /// A full URL, token and folder included. **Ready to point a
    /// webview at** — the parts are not handed out separately because
    /// there is nothing a caller could do with them that this has not
    /// already done, and two places building one URL is two places to
    /// get the escaping wrong.
    pub url: String,
}

/// What a machine says about its editor, without starting anything.
#[derive(Debug, Clone, Default, Serialize, TS)]
pub struct Editor {
    /// `code --version`'s first line over there. **Empty means there is
    /// no editor** — the switch is not drawn at all.
    pub version: String,
    /// Whether `serve-web`'s server is already unpacked over there, so
    /// pressing the switch downloads nothing.
    ///
    /// **What the face does with it is skip the consent**, because the
    /// consent's whole sentence is about a download that is not going
    /// to happen. False errs toward asking.
    pub ready: bool,
}

/// [`Editor`] for that machine (`khor_node::Node::code_here`).
///
/// **A refusal comes back as the default, not as an error.** A machine
/// that cannot answer and a machine with no editor lead to the same
/// next move — draw no button — and the node's own asker already folds
/// the two (`proto::Request::CodeHere`).
pub async fn here(root: &Path, machine: &str) -> Result<Editor, String> {
    here_in(root, None, machine).await
}

pub async fn here_in(root: &Path, node: Option<&Node>, machine: &str) -> Result<Editor, String> {
    here_with(discover(root, node).await?, machine).await
}

pub(crate) async fn here_with(client: CodeClient<'_>, machine: &str) -> Result<Editor, String> {
    let e = client.here(machine).await.unwrap_or_default();
    Ok(Editor {
        version: e.version,
        ready: e.ready,
    })
}

/// Starts (or reuses) that machine's web face and answers the URL to
/// point at it, with `dir` as the folder to open — **empty for none**,
/// which is the machine page's door (2026-09-30): the editor comes up on
/// that machine with nothing open, and the person picks.
///
/// **The first call on a machine can take minutes**, because a machine
/// that has never run it fetches its server first. The face must have
/// said so before calling this; there is no way to ask from here.
pub async fn open(root: &Path, machine: &str, dir: &str) -> Result<CodeAt, String> {
    open_in(root, None, machine, dir).await
}

pub async fn open_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
) -> Result<CodeAt, String> {
    open_with(discover(root, node).await?, machine, dir).await
}

pub(crate) async fn open_with(
    client: CodeClient<'_>,
    machine: &str,
    dir: &str,
) -> Result<CodeAt, String> {
    let (addr, token) = client.open(machine).await?;
    Ok(CodeAt {
        url: url(&addr, &token, dir),
    })
}

/// The editor's address: the server, its token, and the folder when
/// there is one. No `folder` parameter at all for an empty `dir` — an
/// empty one would ask the server for a folder named nothing.
fn url(addr: &impl std::fmt::Display, token: &str, dir: &str) -> String {
    let folder = if dir.is_empty() {
        String::new()
    } else {
        format!("&folder={}", enc(dir))
    };
    format!("http://{addr}/?tkn={token}{folder}")
}

/// Stops that machine's web face and drops this side's pipe.
pub async fn stop(root: &Path, machine: &str) -> Result<(), String> {
    stop_in(root, None, machine).await
}

pub async fn stop_in(root: &Path, node: Option<&Node>, machine: &str) -> Result<(), String> {
    discover(root, node).await?.stop(machine).await
}

async fn discover<'a>(root: &'a Path, node: Option<&'a Node>) -> Result<CodeClient<'a>, String> {
    match node {
        Some(node) => CodeClient::borrowed(node),
        None => CodeClient::discover(root).await,
    }
}

/// A foreground external client can only use its published owner.
pub(crate) async fn foreground<'a>(
    root: &'a Path,
    node: Option<&'a Node>,
) -> Result<CodeClient<'a>, String> {
    match node {
        Some(node) => CodeClient::borrowed(node),
        None => CodeClient::published(root)
            .await?
            .ok_or_else(|| khor_catalog::msg::app_node_stopped().into()),
    }
}

/// Percent-encodes a path for a query string.
///
/// **Hand-rolled and tiny on purpose**: khor has no URL crate, the
/// input is one filesystem path, and the set that must be escaped in a
/// query value is small and fixed. Everything outside the unreserved
/// set goes as `%XX`, which is always correct and only ever uglier than
/// necessary.
fn enc(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_a_space_and_a_hash_survives_the_query_string() {
        // Both of these end a query value if they travel raw, and both
        // are ordinary in a directory name.
        assert_eq!(enc("/a b/c#d"), "/a%20b/c%23d");
    }

    #[test]
    fn a_chinese_directory_is_encoded_bytewise() {
        assert_eq!(enc("/工"), "/%E5%B7%A5");
    }

    #[test]
    fn the_machine_pages_door_opens_no_folder() {
        // 「打开这台机器的 VS Code，不指定目录」: an empty dir is no
        // `folder` at all, not an empty one.
        assert_eq!(
            url(&"127.0.0.1:5000", "t0k", ""),
            "http://127.0.0.1:5000/?tkn=t0k"
        );
        assert_eq!(
            url(&"127.0.0.1:5000", "t0k", "/w/a b"),
            "http://127.0.0.1:5000/?tkn=t0k&folder=/w/a%20b"
        );
    }

    #[test]
    fn an_ordinary_path_is_left_alone() {
        assert_eq!(
            enc("/Users/zgh/Desktop/working/khor"),
            "/Users/zgh/Desktop/working/khor"
        );
    }
}
