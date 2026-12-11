//! The workspace's git layer: what differs from HEAD, shaped for the
//! screen. Every judgment — which letter a path wears, where a hunk
//! sits, what counts as a checkout — is made in the node
//! (`khor_node::git`); this layer renames fields for TS and decides
//! nothing.
//!
//! # Why the diff is not computed here
//!
//! It would be easy to: the file's text already crosses to this
//! process, and HEAD's could ride beside it. **But docs/KHOR.md's third
//! foundation is that the CLI and the GUI are equivalent** — a diff
//! computed in the frontend is a diff `khor` cannot print. The hunk
//! shape on the wire is the same one both faces read.

use std::path::Path;

pub use khor_node::git::{GitExploreQuery, GitExploreResult};
use khor_node::{GitClient, Node};
use serde::Serialize;
use ts_rs::TS;

/// One path that differs from HEAD, and how.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitRow {
    /// Relative to the workspace root, `/`-separated.
    pub path: String,
    /// One of `M`, `A`, `D`, `U` — **git's own letters, not khor's six
    /// state words.** Those belong to sessions (docs/UX.md), and a file
    /// is not a session; these are what every other tool a person uses
    /// already calls them.
    pub mark: String,
}

/// One checkout's state, as of the moment it was read.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitStatus {
    /// Short (`main`). **Empty means there is no name to say** —
    /// detached, or no commit yet — and the head paints nothing rather
    /// than inventing a word for it.
    pub branch: String,
    pub rows: Vec<GitRow>,
    /// The list stopped early rather than being whole.
    pub more: bool,
    /// Commits this branch has that its remote does not, and the other
    /// way round. Both 0 when there is no upstream, which is also what
    /// being in step looks like — the face draws nothing either way.
    pub ahead: u32,
    pub behind: u32,
    /// When this repository last heard from its remote, epoch
    /// milliseconds, **0 meaning never**.
    ///
    /// **The pair above is unsayable without it.** khor never fetches,
    /// so ahead/behind is always「how far it was the last time somebody
    /// did」— and a three-week-old number has exactly the same shape as
    /// a fresh one. The face says the two together or says neither
    /// (工作区批3 cut the pair for this; 2026-09-13 brought it back
    /// with its date attached).
    #[ts(type = "number")]
    pub fetched_ms: i64,
}

/// One place a file differs from HEAD, in the coordinates of the file
/// **as it is now**. Which of the three kinds it is falls out of which
/// half is empty — inserted (`lines` > 0, `was` empty), deleted
/// (`lines` == 0, `was` full), changed (both). There is deliberately no
/// fourth field saying so, because a fourth field can disagree.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitHunk {
    /// 1-based. When `lines` is 0 this is the line the deletion sits
    /// **after**, so a deletion at the top of a file is 0.
    pub at: u32,
    pub lines: u32,
    /// What HEAD had there, one string per line, no terminators.
    pub was: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct GitDiff {
    pub hunks: Vec<GitHunk>,
    pub more: bool,
}

/// One checkout's marks off any machine (`khor_node::Node::
/// git_status_on`; empty names this machine).
///
/// **A refusal arrives as an error, never as an empty list.** No rows
/// means「nothing differs from HEAD」— a clean tree, safe to edit — and
/// that is the one thing that must not be painted when khor could not
/// read the repository at all.
pub async fn status(root: &Path, machine: &str, dir: &str) -> Result<GitStatus, String> {
    status_in(root, None, machine, dir).await
}

pub async fn status_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
) -> Result<GitStatus, String> {
    status_with(GitClient::request(root, node).await?, machine, dir).await
}

pub(crate) async fn status_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
) -> Result<GitStatus, String> {
    let s = client.status(machine, dir).await?;
    Ok(GitStatus {
        branch: s.branch,
        rows: s
            .rows
            .into_iter()
            .map(|(path, mark)| GitRow { path, mark })
            .collect(),
        more: s.more,
        ahead: s.ahead,
        behind: s.behind,
        fetched_ms: s.fetched_ms,
    })
}

/// One file's hunks off any machine (`khor_node::Node::git_diff_on`).
/// Refuses out loud for [`status`]'s reason: no hunks means the file
/// matches HEAD.
pub async fn diff(root: &Path, machine: &str, path: &str) -> Result<GitDiff, String> {
    diff_in(root, None, machine, path).await
}

pub async fn diff_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    path: &str,
) -> Result<GitDiff, String> {
    diff_with(GitClient::request(root, node).await?, machine, path).await
}

pub(crate) async fn diff_with(
    client: GitClient<'_>,
    machine: &str,
    path: &str,
) -> Result<GitDiff, String> {
    let d = client.diff(machine, path).await?;
    Ok(GitDiff {
        hunks: d
            .hunks
            .into_iter()
            .map(|h| GitHunk {
                at: h.at,
                lines: h.lines,
                was: h.was,
            })
            .collect(),
        more: d.more,
    })
}

// ── One file's history (round UX-4, the file page's git 历史) ──────────

/// One commit as a history row reads it (`khor_node::git::Commit`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitCommit {
    /// Full hex; the face shortens it.
    pub id: String,
    pub author: String,
    #[ts(type = "number")]
    pub when_ms: i64,
    pub subject: String,
    /// The message after its first paragraph, trailers included; empty
    /// when there is none.
    pub body: String,
}

/// The commits that changed one file, newest first. `more`: the list or
/// the walk stopped early.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitLog {
    pub commits: Vec<GitCommit>,
    pub more: bool,
}

/// Bounded repository-history metadata. Full messages are fetched by `git_commit`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitCommitSummary {
    pub id: String,
    pub author: String,
    #[ts(type = "number")]
    pub when_ms: i64,
    pub subject: String,
    pub cut: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct GitHistoryPage {
    pub head: Option<String>,
    pub commits: Vec<GitCommitSummary>,
    pub next: Option<String>,
}

/// Branch references available in this checkout, with its current branch separate.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitBranches {
    pub current: Option<String>,
    pub refs: Vec<String>,
    pub more: bool,
}

/// One run of HEAD's lines a commit wrote: `start` 0-based, `len` lines,
/// `commit` an index into [`GitBlame::commits`].
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitBlameRun {
    pub start: u32,
    pub len: u32,
    pub commit: u32,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct GitBlame {
    pub commits: Vec<GitCommit>,
    pub runs: Vec<GitBlameRun>,
}

/// A revision of one file, and where the file as it is now differs from
/// it — the gutter's own shape, so comparing is the diff view.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitShow {
    pub text: String,
    /// The text stopped at the file view's read cap.
    pub cut: bool,
    pub diff: GitDiff,
}

/// One file a commit changed (`khor_node::git::CommitFile`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitCommitFile {
    pub path: String,
    /// Where a rename came from; empty otherwise.
    pub from: String,
    /// `A`, `M`, `D` or `R` — git's own letters.
    pub status: String,
    pub added: u32,
    pub removed: u32,
    /// Not text: no lines are said.
    pub binary: bool,
    /// A side is over the node's byte cap: the counts and no text.
    pub big: bool,
    /// The commit's answer had spent its total byte cap on the files
    /// before this one: the counts and no text.
    pub capped: bool,
    /// The parent's text and the commit's, whole; empty for a binary or
    /// a big file and for the side an addition or a deletion lacks.
    pub before: String,
    pub after: String,
}

/// One commit and what it changed against its first parent. `total`:
/// files changed in all; `more`: the list stopped at the node's cap.
#[derive(Debug, Clone, Serialize, TS)]
pub struct GitCommitShow {
    pub commit: GitCommit,
    pub files: Vec<GitCommitFile>,
    pub total: u32,
    pub more: bool,
}

fn commit(c: khor_node::git::Commit) -> GitCommit {
    GitCommit {
        id: c.id,
        author: c.author,
        when_ms: c.when_ms,
        subject: c.subject,
        body: c.body,
    }
}

fn hunk(h: khor_node::proto::Hunk) -> GitHunk {
    GitHunk {
        at: h.at,
        lines: h.lines,
        was: h.was,
    }
}

/// One file's log off any machine (`khor_node::Node::git_on`).
pub async fn log(root: &Path, machine: &str, path: &str) -> Result<GitLog, String> {
    log_in(root, None, machine, path).await
}

pub async fn log_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    path: &str,
) -> Result<GitLog, String> {
    log_with(GitClient::request(root, node).await?, machine, path).await
}

pub(crate) async fn log_with(
    client: GitClient<'_>,
    machine: &str,
    path: &str,
) -> Result<GitLog, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    match client
        .ask(
            machine,
            &GitAsk::Log {
                path: path.to_owned(),
                limit: 200,
            },
        )
        .await?
    {
        GitAnswer::Log { commits, more } => Ok(GitLog {
            commits: commits.into_iter().map(commit).collect(),
            more,
        }),
        other => Err(format!("{other:?}")),
    }
}

pub async fn branches(root: &Path, machine: &str, dir: &str) -> Result<GitBranches, String> {
    branches_in(root, None, machine, dir).await
}

pub async fn branches_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
) -> Result<GitBranches, String> {
    branches_with(GitClient::request(root, node).await?, machine, dir).await
}

pub(crate) async fn branches_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
) -> Result<GitBranches, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    match client
        .ask(
            machine,
            &GitAsk::Branches {
                dir: dir.to_owned(),
            },
        )
        .await?
    {
        GitAnswer::Branches {
            current,
            refs,
            more,
        } => Ok(GitBranches {
            current,
            refs,
            more,
        }),
        other => Err(format!("{other:?}")),
    }
}

pub async fn explore(
    root: &Path,
    machine: &str,
    dir: &str,
    query: GitExploreQuery,
) -> Result<GitExploreResult, String> {
    explore_in(root, None, machine, dir, query).await
}

pub async fn explore_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
    query: GitExploreQuery,
) -> Result<GitExploreResult, String> {
    explore_with(GitClient::request(root, node).await?, machine, dir, query).await
}

pub(crate) async fn explore_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
    query: GitExploreQuery,
) -> Result<GitExploreResult, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    match client
        .ask(
            machine,
            &GitAsk::Explore {
                dir: dir.to_owned(),
                query,
            },
        )
        .await?
    {
        GitAnswer::Explore { result } => Ok(result),
        _ => Err("Expected a Git workspace result".into()),
    }
}

/// All parents reachable from a checkout or branch snapshot.
pub async fn history(
    root: &Path,
    machine: &str,
    dir: &str,
    cursor: Option<&str>,
    limit: u32,
    reference: Option<&str>,
    snapshot: Option<&str>,
) -> Result<GitHistoryPage, String> {
    history_in(root, None, machine, dir, cursor, limit, reference, snapshot).await
}

pub async fn history_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
    cursor: Option<&str>,
    limit: u32,
    reference: Option<&str>,
    snapshot: Option<&str>,
) -> Result<GitHistoryPage, String> {
    history_with(
        GitClient::request(root, node).await?,
        machine,
        dir,
        cursor,
        limit,
        reference,
        snapshot,
    )
    .await
}

pub(crate) async fn history_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
    cursor: Option<&str>,
    limit: u32,
    reference: Option<&str>,
    snapshot: Option<&str>,
) -> Result<GitHistoryPage, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    let dir = dir.to_owned();
    let cursor = cursor.map(str::to_owned);
    let question = match (snapshot, reference) {
        (Some(commit), _) => GitAsk::SnapshotLog {
            dir,
            commit: commit.to_owned(),
            cursor,
            limit,
        },
        (None, Some(reference)) => GitAsk::BranchLog {
            dir,
            reference: reference.to_owned(),
            cursor,
            limit,
        },
        (None, None) => GitAsk::RepositoryLog { dir, cursor, limit },
    };
    match client.ask(machine, &question).await? {
        GitAnswer::RepositoryLog {
            head,
            commits,
            next,
        } => Ok(GitHistoryPage {
            head,
            commits: commits
                .into_iter()
                .map(|c| GitCommitSummary {
                    id: c.id,
                    author: c.author,
                    when_ms: c.when_ms,
                    subject: c.subject,
                    cut: c.cut,
                })
                .collect(),
            next,
        }),
        other => Err(format!("{other:?}")),
    }
}

/// Who wrote each of one file's lines, as HEAD has it.
pub async fn blame(root: &Path, machine: &str, path: &str) -> Result<GitBlame, String> {
    blame_in(root, None, machine, path).await
}

pub async fn blame_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    path: &str,
) -> Result<GitBlame, String> {
    blame_with(GitClient::request(root, node).await?, machine, path).await
}

pub(crate) async fn blame_with(
    client: GitClient<'_>,
    machine: &str,
    path: &str,
) -> Result<GitBlame, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    match client
        .ask(
            machine,
            &GitAsk::Blame {
                path: path.to_owned(),
            },
        )
        .await?
    {
        GitAnswer::Blame { commits, runs } => Ok(GitBlame {
            commits: commits.into_iter().map(commit).collect(),
            runs: runs
                .into_iter()
                .map(|r| GitBlameRun {
                    start: r.start,
                    len: r.len,
                    commit: r.commit,
                })
                .collect(),
        }),
        other => Err(format!("{other:?}")),
    }
}

/// One file as revision `rev` had it.
pub async fn show(root: &Path, machine: &str, path: &str, rev: &str) -> Result<GitShow, String> {
    show_in(root, None, machine, path, rev).await
}

pub async fn show_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    path: &str,
    rev: &str,
) -> Result<GitShow, String> {
    show_with(GitClient::request(root, node).await?, machine, path, rev).await
}

pub(crate) async fn show_with(
    client: GitClient<'_>,
    machine: &str,
    path: &str,
    rev: &str,
) -> Result<GitShow, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    let q = GitAsk::Show {
        path: path.to_owned(),
        rev: rev.to_owned(),
    };
    match client.ask(machine, &q).await? {
        GitAnswer::Show {
            text,
            cut,
            hunks,
            more,
        } => Ok(GitShow {
            text,
            cut,
            diff: GitDiff {
                hunks: hunks.into_iter().map(hunk).collect(),
                more,
            },
        }),
        other => Err(format!("{other:?}")),
    }
}

/// Whether that directory is a checkout (`khor_node::Node::checkout_on`;
/// empty names this machine). **Asked beside [`status`], not after it**:
/// the workspace row's branch-or-folder corner is this answer, and the
/// status walk is the one that can be slow or fail
/// (docs/SHELL.md 第五轮 第 6 条).
pub async fn checkout(root: &Path, machine: &str, dir: &str) -> Result<bool, String> {
    checkout_in(root, None, machine, dir).await
}

pub async fn checkout_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
) -> Result<bool, String> {
    checkout_with(GitClient::request(root, node).await?, machine, dir).await
}

pub(crate) async fn checkout_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
) -> Result<bool, String> {
    client.checkout(machine, dir).await
}

/// One commit of the repository `dir` is in, and what it changed
/// (the commit page, COMMITS-BRIEF 2026-10-12).
pub async fn commit_show(
    root: &Path,
    machine: &str,
    dir: &str,
    rev: &str,
) -> Result<GitCommitShow, String> {
    commit_show_in(root, None, machine, dir, rev).await
}

pub async fn commit_show_in(
    root: &Path,
    node: Option<&Node>,
    machine: &str,
    dir: &str,
    rev: &str,
) -> Result<GitCommitShow, String> {
    commit_show_with(GitClient::request(root, node).await?, machine, dir, rev).await
}

pub(crate) async fn commit_show_with(
    client: GitClient<'_>,
    machine: &str,
    dir: &str,
    rev: &str,
) -> Result<GitCommitShow, String> {
    use khor_node::git::{GitAnswer, GitAsk};
    let q = GitAsk::Commit {
        root: dir.to_owned(),
        rev: rev.to_owned(),
    };
    match client.ask(machine, &q).await? {
        GitAnswer::Commit {
            commit: c,
            files,
            total,
            more,
        } => Ok(GitCommitShow {
            commit: commit(c),
            files: files
                .into_iter()
                .map(|f| GitCommitFile {
                    path: f.path,
                    from: f.from,
                    status: f.status,
                    added: f.added,
                    removed: f.removed,
                    binary: f.binary,
                    big: f.big,
                    capped: f.capped,
                    before: f.before,
                    after: f.after,
                })
                .collect(),
            total,
            more,
        }),
        other => Err(format!("{other:?}")),
    }
}

/// Foreground external windows never initialize a standalone fallback.
pub(crate) async fn foreground<'a>(
    root: &'a Path,
    node: Option<&'a Node>,
) -> Result<GitClient<'a>, String> {
    match node {
        Some(node) => GitClient::borrowed(node),
        None => GitClient::published(root)
            .await?
            .ok_or_else(|| khor_catalog::msg::app_node_stopped().into()),
    }
}
