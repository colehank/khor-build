//! **One table, however many servers.** Every command this crate
//! answers over HTTP is named here exactly once. Today one skin
//! dispatches through it — the dev bridge (`src/bin/bridge.rs`,
//! loopback and no auth, for browser verification); the LAN listener a
//! phone opens is the next one and is why these arms left that file
//! ahead of it (批⑦). The tauri app is the third caller and reaches the
//! same functions through its own handler list.
//!
//! Copying the forty-two arms into the second server would have made
//! **three** tables of one fact, and `tests/command_tables.rs` has the
//! reason that is worse than it sounds: each way two tables can
//! disagree is silent in the direction nobody is looking. That gate can
//! compare two; the third would have been a table nothing checks at
//! all.
//!
//! This layer decides nothing. It reads arguments off JSON, refuses the
//! malformed ones by name, and hands the answer back as a JSON string —
//! the judgments are the functions it calls.

use std::borrow::Cow;

use khor_node::{
    DirectoryEdit, FileClient, SessionId,
    face_accounts::{self, AccountEdit},
    face_control::{self, AgentStart},
    face_edits::{self, DeviceEdit, PlaceEdit, SessionEdit},
    face_places, face_reads,
};

#[cfg(all(test, target_os = "linux"))]
#[path = "api_file_save_owner_tests.rs"]
mod file_save_owner_tests;

pub fn answer(
    rt: &tokio::runtime::Runtime,
    root: &std::path::Path,
    cmd: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    answer_with(
        RuntimeDriver::Runtime(rt),
        root,
        None,
        None,
        cmd,
        Cow::Borrowed(args),
    )
}

pub fn answer_on(
    rt: &tokio::runtime::Handle,
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    cmd: &str,
    args: serde_json::Value,
) -> Result<String, String> {
    answer_with(
        RuntimeDriver::Handle(rt),
        root,
        node,
        None,
        cmd,
        Cow::Owned(args),
    )
}

/// The in-process HTTP face uses the same fixed Client as foreground calls.
/// Local preferences and tab cache remain usable before Node readiness; other
/// operations capture the supplied owner once for the existing Shared dispatch.
pub fn answer_resident_on(
    rt: &tokio::runtime::Handle,
    client: &crate::client::Client,
    cmd: &str,
    args: serde_json::Value,
) -> Result<String, String> {
    let local = matches!(
        cmd,
        "tabs_list"
            | "tabs_open"
            | "tabs_go"
            | "tabs_focus"
            | "tabs_close"
            | "tabs_pin"
            | "tabs_reorder"
            | "tabs_save"
            | "about"
            | "config"
            | "set_config"
            | "web_key"
            | "rotate_web_key"
            | "lock_state"
            | "set_lock"
            | "set_lock_pin"
            | "set_lock_timeout"
            | "unlock"
    );
    let node = if local {
        None
    } else {
        Some(
            client
                .node()?
                .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?,
        )
    };
    answer_with(
        RuntimeDriver::Handle(rt),
        client.root(),
        node.as_ref(),
        Some(client),
        cmd,
        Cow::Owned(args),
    )
}

/// Capture the same file reply before HTTP encodes it into bounded chunks.
/// The native and dev adapters keep their existing JSON string contract.
pub fn read_text_on(
    rt: &tokio::runtime::Handle,
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    args: &serde_json::Value,
) -> Result<crate::files::FileText, String> {
    read_text_with(
        &RuntimeDriver::Handle(rt),
        root,
        node.map(AsRef::as_ref),
        args,
    )
}

fn read_text_with(
    rt: &RuntimeDriver<'_>,
    root: &std::path::Path,
    node: Option<&khor_node::Node>,
    args: &serde_json::Value,
) -> Result<crate::files::FileText, String> {
    rt.block_on(Box::pin(crate::files::read_text_in(
        root,
        node,
        required_string(args, "machine")?,
        required_string(args, "path")?,
    )))
}

enum RuntimeDriver<'a> {
    Runtime(&'a tokio::runtime::Runtime),
    Handle(&'a tokio::runtime::Handle),
}

impl RuntimeDriver<'_> {
    fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        match self {
            // The dev bridge uses a current-thread runtime. Runtime::block_on
            // drives its I/O and timers even when there is no worker thread.
            Self::Runtime(runtime) => runtime.block_on(future),
            Self::Handle(handle) => handle.block_on(future),
        }
    }
}

pub(crate) async fn with_resident_deadline<T>(
    operation: impl std::future::Future<Output = Result<T, String>>,
    timed_out: impl FnOnce() -> String,
) -> Result<T, String> {
    tokio::time::timeout(khor_node::ipc::DEADLINE_LOCAL, operation)
        .await
        .map_err(|_| timed_out())?
}

fn required_string<'a>(args: &'a serde_json::Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("missing arg: {name}"))
}

fn optional_string(args: &serde_json::Value, name: &str) -> Result<Option<String>, String> {
    match args.get(name) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(str::to_owned)
            .map(Some)
            .ok_or_else(|| format!("arg is not a string: {name}")),
    }
}

fn required_u64(args: &serde_json::Value, name: &str) -> Result<u64, String> {
    args.get(name)
        .and_then(|value| value.as_u64())
        .ok_or_else(|| format!("missing number arg: {name}"))
}

fn answer_with(
    rt: RuntimeDriver<'_>,
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    client: Option<&crate::client::Client>,
    cmd: &str,
    args: Cow<'_, serde_json::Value>,
) -> Result<String, String> {
    // In unoptimized builds the full command match reserves stack for
    // unrelated operations. Poll cold peer dials outside that call frame.
    match cmd {
        "load" => answer_load(rt, root, node, &args),
        _ => answer_command(rt, root, node, client, cmd, args),
    }
}

// `top` is required, the `cells` rule: how many rows fit is the
// screen's fact, and a default here would be this layer sizing
// a table it cannot see.
// `by`/`desc` rank the table on the machine it is about, before
// the cut (`khor_core::TopBy`): a shared box runs ten thousand
// processes, and the alternative is either all of them on the
// wire or a cut ordered by the wrong column. Absent means the
// node's own busiest-first, which is what the enum defaults to;
// a word this build does not know is **refused by name** rather
// than quietly read as that default — a face asking for 显存 and
// silently getting CPU is the neighbouring-value mistake, and
// it would look exactly like a working sort.
fn answer_load(
    rt: RuntimeDriver<'_>,
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    args: &serde_json::Value,
) -> Result<String, String> {
    let by = match optional_string(args, "by")?.as_deref() {
        None | Some("") | Some("busiest") => khor_core::TopBy::Busiest,
        Some("pid") => khor_core::TopBy::Pid,
        Some("name") => khor_core::TopBy::Name,
        Some("user") => khor_core::TopBy::User,
        Some("cpu") => khor_core::TopBy::Cpu,
        Some("mem") => khor_core::TopBy::Mem,
        Some("gpu") => khor_core::TopBy::Gpu,
        Some("vram") => khor_core::TopBy::Vram,
        Some("time") => khor_core::TopBy::Time,
        Some("status") => khor_core::TopBy::Status,
        // Two words for two different times, and the pair is
        // the reason both are spelled out: `time` is the wall
        // clock a process has been up, `cputime` is the CPU it
        // has burned. A machine on four cores can have burned
        // four times the first.
        Some("cputime") => khor_core::TopBy::CpuTime,
        Some("io") => khor_core::TopBy::Io,
        Some(other) => return Err(format!("no such column: {other}")),
    };
    let desc = args.get("desc").and_then(|v| v.as_bool()).unwrap_or(true);
    let machine = required_string(args, "machine")?;
    let top = required_u64(args, "top")? as u32;
    to_json(&rt.block_on(async {
        match node {
            Some(node) => {
                khor_node::face_live::load(node.clone(), machine.to_owned(), top, by, desc).await
            }
            None => crate::load(root, machine, top, by, desc).await,
        }
    })?)
}

fn answer_command(
    rt: RuntimeDriver<'_>,
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    client: Option<&crate::client::Client>,
    cmd: &str,
    mut args: Cow<'_, serde_json::Value>,
) -> Result<String, String> {
    let str_arg = |name: &str| required_string(&args, name);
    let arg = |name: &str| str_arg(name).map(str::to_owned);
    // Missing is an error, not a silent false: a bool that defaults would
    // turn a typo'd argument name into "unpin", which looks like the
    // button working and doing the opposite.
    let flag = |name: &str| {
        args.get(name)
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("missing bool arg: {name}"))
    };
    // Absent means "leave that axis alone" (`restyle`), so absent is not
    // an error here — but **present and the wrong shape still is**. A
    // malformed value quietly read as absent would report a change that
    // took while nothing moved.
    let opt_str = |name: &str| optional_string(&args, name);
    let opt_colors = || -> Result<Option<Vec<String>>, String> {
        match args.get("colors") {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .map(|c| {
                    c.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "a color is not a string".to_owned())
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(_) => Err("arg is not a list: colors".to_owned()),
        }
    };
    // Whole and in range is the frame contract; a fraction or a
    // negative quietly truncated would answer a different poll than the
    // one asked.
    let num = |name: &str| required_u64(&args, name);
    let snapshot_timeout = || khor_catalog::msg::storage_io_busy().to_owned();
    let file_node = node.map(std::sync::Arc::as_ref);
    let content = khor_node::session_content::remote::Client::new(root, file_node);
    let transfer = match (file_node, &rt) {
        (Some(node), RuntimeDriver::Handle(rt)) => {
            Some(crate::term::ResidentTransfer::new(node, rt))
        }
        _ => None,
    };
    let edit_session = |id: String, edit| {
        let id = SessionId(id);
        rt.block_on(async {
            match node {
                Some(node) => {
                    with_resident_deadline(
                        face_edits::resident_session(node.clone(), id, edit),
                        || {
                            khor_catalog::msg::session_edit_unconfirmed(
                                khor_catalog::msg::serve_op_timed_out(
                                    "FaceSessionEdit",
                                    khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                                ),
                            )
                        },
                    )
                    .await
                }
                None => face_edits::session(root, id, edit).await,
            }
        })?;
        Ok("null".to_owned())
    };
    let network = |action: khor_node::face_network::Action| {
        let deadline = action.deadline();
        let read = action.is_read();
        rt.block_on(async {
            match node {
                Some(node) => tokio::time::timeout(
                    deadline,
                    khor_node::face_network::resident(node.clone(), action),
                )
                .await
                .map_err(|e| {
                    if read {
                        e.to_string()
                    } else {
                        khor_catalog::msg::network_edit_unconfirmed(e)
                    }
                })?,
                None => khor_node::face_network::request(root, action).await,
            }
        })
    };
    let edit_device = |edit| {
        rt.block_on(async {
            match node {
                Some(node) => {
                    with_resident_deadline(face_edits::resident_device(node.clone(), edit), || {
                        khor_catalog::msg::device_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceDeviceEdit",
                                khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                            ),
                        )
                    })
                    .await
                }
                None => face_edits::device(root, edit).await,
            }
        })
    };
    let edit_account = |edit: AccountEdit| {
        rt.block_on(async {
            match node {
                Some(node) => {
                    with_resident_deadline(face_accounts::resident(node.clone(), edit), || {
                        khor_catalog::msg::account_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceAccountEdit",
                                khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                            ),
                        )
                    })
                    .await
                }
                None => face_accounts::edit(root, edit).await,
            }
        })
    };
    let edit_place = |edit: PlaceEdit| {
        let budget = edit.deadline();
        rt.block_on(async {
            match node {
                Some(node) => {
                    tokio::time::timeout(budget, face_edits::resident_place(node.clone(), edit))
                        .await
                        .map_err(|_| {
                            khor_catalog::msg::place_edit_unconfirmed(
                                khor_catalog::msg::serve_op_timed_out(
                                    "FacePlaceEdit",
                                    budget.as_secs(),
                                ),
                            )
                        })?
                }
                None => face_edits::place(root, edit).await,
            }
        })
        .map(|()| "null".to_owned())
    };
    match cmd {
        "khor_agent" => to_json(&rt.block_on(Box::pin(crate::khor_agent_in(
            root,
            node,
            &arg("machine")?,
            &arg("action")?,
            args.get("payload").ok_or("missing payload")?,
        )))?),
        "console_catalog" => to_json(&crate::console::catalog()),
        "console_complete" => to_json(&rt.block_on(Box::pin(
            crate::console_complete::complete_in(root, node, &arg("line")?, num("caret")? as usize),
        ))?),
        "console_run" => to_json(
            &rt.block_on(Box::pin(crate::console::submit_in(
                root,
                node,
                &arg("line")?,
                &arg("token")?,
                opt_str("input")?.as_deref(),
                opt_str("session")?
                    .as_deref()
                    .unwrap_or(khor_node::wide::BROADCAST),
                true,
            )))?,
        ),
        "session_drafts" => to_json(&rt.block_on(async {
            match node {
                Some(node) => khor_node::session_drafts::resident_list(node).await,
                None => crate::session_drafts(root).await,
            }
        })?),
        "session_draft_edit" => {
            let revision: crate::DraftRevision = serde_json::from_value(
                args.get("revision")
                    .cloned()
                    .ok_or("missing editor revision")?,
            )
            .map_err(|e| e.to_string())?;
            let parents: Vec<String> = serde_json::from_value(
                args.get("parents")
                    .cloned()
                    .ok_or("missing editor parents")?,
            )
            .map_err(|e| e.to_string())?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => {
                        khor_node::session_drafts::resident_edit(node, revision, parents).await
                    }
                    None => crate::edit_session_draft(root, revision, parents).await,
                }
            })?)
        }
        "sessions" => {
            let by = arg("by")?;
            match node {
                Some(node) => {
                    let mode = face_reads::session_arrangement(&by)?;
                    let rows = rt.block_on(with_resident_deadline(
                        face_reads::resident_sessions(node.clone(), mode),
                        snapshot_timeout,
                    ))?;
                    to_json(rows.as_ref())
                }
                None => to_json(&rt.block_on(crate::list_sessions_on(root, &by))?),
            }
        }
        // `cells` is required rather than defaulted: it is a measured
        // pixel width, and a default would be this layer inventing a
        // resolution for a screen it cannot see.
        "day_strips" => {
            let cells = num("cells")? as u32;
            let rows = match node {
                Some(node) => rt.block_on(with_resident_deadline(
                    face_reads::resident_day_strips(node.clone(), cells),
                    snapshot_timeout,
                ))?,
                None => rt.block_on(crate::day_strips(root, cells))?,
            };
            to_json(&rows)
        }
        // One read of one local table, no arguments: a workspace is a
        // decision and decisions replicate, so there is no machine to
        // ask (`workspaces` module head).
        "workspaces" => {
            let rows = match node {
                Some(node) => rt.block_on(with_resident_deadline(
                    face_places::resident_workspaces(node.clone()),
                    snapshot_timeout,
                ))?,
                None => rt.block_on(crate::workspaces::workspaces(root))?,
            };
            to_json(&rows)
        }
        // ── the browsing tabs (docs/SHELL.md 第 2 条) ────────────────
        //
        // **A file on this disk, not this window's storage**, so
        // `khor tabs` can list, open and close the same rows. The five
        // below are the whole surface, and every one of them answers
        // with the list as it now stands — a caller that had to ask
        // again to find out what its own write did would be two reads
        // out of step for as long as the round trip takes.
        //
        // `kind` is always given: `page` today, and the store is keyed
        // by it so a second browsing kind lands beside rather than
        // inside (`khor_node::tabs`).
        "tabs_list" => match client {
            Some(client) => to_json(&rt.block_on(Box::pin(client.tabs_list(&arg("kind")?)))?),
            None => to_json(&crate::tabs::list(root, &arg("kind")?)),
        },
        // Both places may be empty — that is the fresh tab the 「+」
        // mints, and it is a real state rather than a half-made row.
        "tabs_open" => match client {
            Some(client) => to_json(&rt.block_on(Box::pin(client.tabs_open(
                arg("kind")?,
                opt_str("device")?.unwrap_or_default(),
                opt_str("url")?.unwrap_or_default(),
                opt_str("session")?.unwrap_or_default(),
                opt_str("after")?.unwrap_or_default(),
                opt_str("view")?,
                opt_str("request")?,
            )))?),
            None => to_json(&crate::tabs::open(
                root,
                &arg("kind")?,
                &opt_str("device")?.unwrap_or_default(),
                &opt_str("url")?.unwrap_or_default(),
                &opt_str("session")?.unwrap_or_default(),
                &opt_str("after")?.unwrap_or_default(),
                opt_str("view")?.as_deref(),
                opt_str("request")?.as_deref(),
            )?),
        },
        "tabs_go" => match client {
            Some(client) => to_json(&rt.block_on(Box::pin(client.tabs_go(
                &arg("kind")?,
                arg("id")?,
                opt_str("device")?.unwrap_or_default(),
                opt_str("url")?.unwrap_or_default(),
                opt_str("title")?.unwrap_or_default(),
                opt_str("view")?,
            )))?),
            None => to_json(&crate::tabs::go(
                root,
                &arg("kind")?,
                &arg("id")?,
                &opt_str("device")?.unwrap_or_default(),
                &opt_str("url")?.unwrap_or_default(),
                &opt_str("title")?.unwrap_or_default(),
                opt_str("view")?.as_deref(),
            )?),
        },
        "tabs_focus" => match client {
            Some(client) => {
                to_json(&rt.block_on(Box::pin(client.tabs_focus(&arg("kind")?, arg("id")?)))?)
            }
            None => to_json(&crate::tabs::focus(root, &arg("kind")?, &arg("id")?)?),
        },
        "tabs_close" => match client {
            Some(client) => {
                to_json(&rt.block_on(Box::pin(client.tabs_close(&arg("kind")?, arg("id")?)))?)
            }
            None => to_json(&crate::tabs::close(root, &arg("kind")?, &arg("id")?)?),
        },
        "tabs_pin" => match client {
            Some(client) => to_json(&rt.block_on(Box::pin(client.tabs_pin(
                &arg("kind")?,
                arg("id")?,
                flag("on")?,
            )))?),
            None => to_json(&crate::tabs::pin(
                root,
                &arg("kind")?,
                &arg("id")?,
                flag("on")?,
            )?),
        },
        // The whole column, for the one gesture that cannot be spelled
        // as a close and an open: a drag that reorders. The ids are
        // still the node's to mint.
        "tabs_reorder" => {
            let ids: Vec<String> =
                serde_json::from_value(args.get("ids").cloned().unwrap_or(serde_json::Value::Null))
                    .map_err(|e| format!("arg is not a tab id list: ids ({e})"))?;
            match client {
                Some(client) => to_json(&rt.block_on(Box::pin(client.tabs_reorder(
                    &arg("kind")?,
                    arg("session")?,
                    ids,
                )))?),
                None => to_json(&crate::tabs::reorder(
                    root,
                    &arg("kind")?,
                    &arg("session")?,
                    &ids,
                )?),
            }
        }
        "tabs_save" => {
            // **Shape-checked by serde rather than field by field**, and
            // a malformed one is refused out loud: this is the only
            // argument on this layer that is a structure, and a
            // half-read column would be a list of tabs with rows
            // silently missing.
            let want: crate::tabs::TabsOpen = serde_json::from_value(
                args.get("open").cloned().unwrap_or(serde_json::Value::Null),
            )
            .map_err(|e| format!("arg is not a tab list: open ({e})"))?;
            match client {
                Some(client) => {
                    to_json(&rt.block_on(Box::pin(client.tabs_save(&arg("kind")?, want)))?)
                }
                None => to_json(&crate::tabs::save_all(root, &arg("kind")?, &want)?),
            }
        }
        // `machine` empty is this one, the way every path verb here
        // spells it.
        "ws_add" => edit_place(PlaceEdit::WorkspaceAdd {
            machine: opt_str("machine")?.unwrap_or_default(),
            path: arg("path")?,
        }),
        // **The two writes take a `device`, not a `machine`**: a row
        // whose machine has left the table has no name and is exactly
        // the row that has to stay removable (`workspaces::ws_rm`).
        "ws_rm" => edit_place(PlaceEdit::WorkspaceRemove {
            device: arg("device")?,
            path: arg("path")?,
        }),
        // `on` is explicit rather than a toggle: a toggle sent twice is a
        // no-op nobody can see.
        "ws_pin" => edit_place(PlaceEdit::WorkspacePin {
            device: arg("device")?,
            path: arg("path")?,
            on: flag("on")?,
        }),
        // When that directory last changed. Refuses out loud; the face
        // paints nothing where the time would have been, which is a
        // blank corner and not a wrong date.
        "touched" => {
            let machine = opt_str("machine")?.unwrap_or_default();
            let path = arg("path")?;
            let at_ms = match node {
                Some(node) => rt.block_on(async {
                    tokio::time::timeout(
                        khor_node::ipc::DEADLINE_FAR,
                        node.touched(&machine, &path),
                    )
                    .await
                    .map_err(|_| {
                        khor_catalog::msg::serve_op_timed_out(
                            "TouchedOn",
                            khor_node::ipc::DEADLINE_FAR.as_secs(),
                        )
                    })?
                })?,
                None => rt.block_on(crate::workspaces::touched(root, &machine, &path))?,
            };
            to_json(&at_ms)
        }
        "dirs_begin" => {
            let scopes: Vec<crate::files::DirWatchScope> =
                serde_json::from_value(args.get("scopes").cloned().ok_or("missing arg: scopes")?)
                    .map_err(|error| error.to_string())?;
            to_json(&rt.block_on(crate::files::dirs_begin(root, &arg("machine")?, scopes))?)
        }
        "dirs_wait" => {
            // Validate the same wire shape as native, but never hold the
            // serial HTTP bridge while waiting for a filesystem event.
            u32::try_from(num("wait_ms")?).map_err(|_| "wait_ms exceeds u32".to_owned())?;
            to_json(&rt.block_on(crate::files::dirs_wait(
                root,
                &arg("machine_id")?,
                &arg("id")?,
                opt_str("cursor")?.as_deref(),
                0,
            ))?)
        }
        "dirs_leave" => {
            rt.block_on(crate::files::dirs_leave(
                root,
                &arg("machine_id")?,
                &arg("id")?,
            ))?;
            Ok("null".into())
        }
        "stat_text" => to_json(&rt.block_on(Box::pin(crate::files::stat_text_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        )))?),
        "read_text" => file_text_json(&read_text_with(&rt, root, file_node, &args)?),
        // What differs from HEAD: one question per workspace, and one
        // per file opened. Both refuse out loud rather than answering
        // empty — an empty answer is「clean」, which is the one reading
        // that must never be a guess (`crate::git`).
        "git_status" => to_json(&rt.block_on(crate::git::status_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
        ))?),
        // Whether that directory is a repository at all — one stat,
        // asked beside `git_status` so the row's corner never waits on
        // the walk (docs/SHELL.md 第五轮 第 6 条).
        "checkout" => to_json(&rt.block_on(crate::git::checkout_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
        ))?),
        "git_diff" => to_json(&rt.block_on(crate::git::diff_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        ))?),
        // One file's history (round UX-4): its log, its blame, a revision.
        "git_log" => to_json(&rt.block_on(crate::git::log_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        ))?),
        "git_history" => to_json(&rt.block_on(crate::git::history_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
            opt_str("cursor")?.as_deref(),
            u32::try_from(num("limit")?).map_err(|_| "limit exceeds u32".to_owned())?,
            opt_str("reference")?.as_deref(),
            opt_str("snapshot")?.as_deref(),
        ))?),
        "git_explore" => {
            let query =
                serde_json::from_value(args.get("query").cloned().ok_or("missing Git query")?)
                    .map_err(|error| error.to_string())?;
            to_json(&rt.block_on(crate::git::explore_in(
                root,
                file_node,
                &arg("machine")?,
                &arg("dir")?,
                query,
            ))?)
        }
        "git_branches" => to_json(&rt.block_on(crate::git::branches_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
        ))?),
        "git_blame" => to_json(&rt.block_on(crate::git::blame_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        ))?),
        "git_show" => to_json(&rt.block_on(crate::git::show_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
            &arg("rev")?,
        ))?),
        // One commit of a repository and what it changed (the commit page).
        "git_commit" => to_json(&rt.block_on(crate::git::commit_show_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
            &arg("rev")?,
        ))?),
        // Saving an edit. **`was` is required even when empty** — same
        // shape and the same reason as `rename_session`'s `title`
        // above: an empty one is a real claim (「there should be no
        // file here」), and a missing argument read as "" would turn a
        // frontend typo into a save that clobbers.
        // VS Code on a machine. `code_here` is a probe with no side
        // effect; `code_open` starts a process over there and can take
        // minutes on a first run, which is why the face asks before it
        // calls this and never the other way round.
        // A file shaped for a screen that is not a code view: an
        // image, an SVG, or a document rendered to HTML. One call,
        // because what a file turns out to be is the node's answer and
        // not a question the face can ask first.
        "file_resource_open" => {
            to_json(&rt.block_on(Box::pin(crate::resource_preview::open_in(
                root,
                node,
                &arg("machine")?,
                &arg("path")?,
                args.get("html").and_then(|v| v.as_str()).map(str::to_owned),
            )))?)
        }
        "file_resource_touch" => {
            crate::resource_preview::touch(&arg("id")?)?;
            Ok("null".into())
        }
        "file_resource_close" => {
            crate::resource_preview::close(&arg("id")?);
            Ok("null".into())
        }
        "preview" => to_json(
            &rt.block_on(Box::pin(crate::files::preview_in(
                root,
                file_node,
                &arg("machine")?,
                &arg("path")?,
                args.get("officeBytes")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
            )))?,
        ),
        "code_here" => {
            to_json(&rt.block_on(crate::code::here_in(root, file_node, &arg("machine")?))?)
        }
        "code_open" => to_json(&rt.block_on(crate::code::open_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("dir")?,
        ))?),
        "code_stop" => {
            rt.block_on(crate::code::stop_in(root, file_node, &arg("machine")?))?;
            Ok("null".to_owned())
        }
        "write_text" => {
            let machine = arg("machine")?;
            let path = arg("path")?;
            let was = arg("was")?;
            let wrote = match (file_node, &mut args) {
                (Some(node), Cow::Owned(args)) => {
                    // Move the decoded Web text into the write worker's body.
                    let Some(serde_json::Value::String(text)) =
                        args.get_mut("text").map(serde_json::Value::take)
                    else {
                        return Err("missing arg: text".to_owned());
                    };
                    crate::files::save_receipt(rt.block_on(Box::pin(node.save_resident(
                        &machine,
                        &path,
                        &was,
                        text.into_bytes(),
                    ))))?
                }
                (_, args) => {
                    let text = args
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("missing arg: text")?;
                    rt.block_on(Box::pin(crate::files::write_text_in(
                        root, file_node, &machine, &path, &was, text,
                    )))?
                }
            };
            to_json(&wrote)
        }
        // No machine argument: the three texts come from the caller and
        // nothing is written (`crate::files::merge_text`).
        "merge_text" => to_json(&crate::files::merge_text(
            &arg("base")?,
            &arg("mine")?,
            &arg("theirs")?,
        )),
        "devices" => to_json(&rt.block_on(async {
            match node {
                Some(node) => {
                    let devices = with_resident_deadline(
                        face_reads::resident_devices(node.clone()),
                        snapshot_timeout,
                    )
                    .await?;
                    Ok(crate::device_rows(devices))
                }
                None => crate::list_devices(root).await,
            }
        })?),
        // The 额度 page: one ring per registered account, wherever its
        // key lives (`Node::quota_board`).
        "quota_board" => to_json(&rt.block_on(async {
            match node {
                Some(node) => khor_node::face_quota::resident(node.clone()).await,
                None => crate::quota_board(root).await,
            }
        })?),
        "subscription_candidates" => to_json(&rt.block_on(crate::subscriptions::discover_in(
            root,
            node,
            &arg("machine")?,
        ))?),
        "import_subscription" => to_json(&rt.block_on(crate::subscriptions::import_in(
            root,
            node,
            &arg("machine")?,
            &arg("provider")?,
        ))?),
        "register_account" => {
            // `budget` absent is "no budget"; present and not a number
            // is refused, the `restyle` rule (a malformed value quietly
            // read as absent would register an account with no ceiling
            // while the form said one).
            let budget = match args.get("budget") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    v.as_f64()
                        .ok_or_else(|| "arg is not a number: budget".to_owned())?,
                ),
            };
            // `kind` is required rather than defaulted to 「bill」 for
            // `budget`'s reason one step further: a page that failed to
            // send it would register a *billed* account for somebody
            // who picked 订阅, and the refusal they would then read is
            // 「密钥是空的」 — a sentence about a box the form never
            // showed them.
            to_json(
                &edit_account(crate::account_registration(
                    &arg("name")?,
                    &arg("provider")?,
                    &arg("kind")?,
                    opt_str("base_url")?.as_deref(),
                    &arg("key")?,
                    budget,
                )?)?
                .into_id()?,
            )
        }
        "remove_account" => {
            edit_account(AccountEdit::Remove { id: arg("id")? })?.into_changed()?;
            Ok("null".to_owned())
        }
        // 置顶 / 取消置顶. `flag`, not a defaulting bool: a typo'd
        // argument name read as `false` would look like the menu
        // working and doing the opposite — the reason `flag` exists.
        "pin_account" => {
            edit_account(AccountEdit::Pin {
                id: arg("id")?,
                on: flag("on")?,
            })?
            .into_changed()?;
            Ok("null".to_owned())
        }
        // 改名: the 额度 row's double-click — the name and nothing else.
        "rename_account" => {
            edit_account(AccountEdit::Rename {
                id: arg("id")?,
                name: arg("name")?,
            })?
            .into_changed()?;
            Ok("null".to_owned())
        }
        // 编辑. **`key` absent means「leave the stored key alone」**, and
        // that is why it is `opt_str` rather than `arg`: an edit of the
        // name must not make somebody paste a secret again. Present and
        // the wrong shape is still refused — a malformed key read as
        // absent would report a rotation that never happened.
        "update_account" => {
            let budget = match args.get("budget") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    v.as_f64()
                        .ok_or_else(|| "arg is not a number: budget".to_owned())?,
                ),
            };
            edit_account(AccountEdit::Update {
                id: arg("id")?,
                name: arg("name")?,
                base_url: opt_str("base_url")?,
                key: opt_str("key")?,
                budget,
                unit: opt_str("unit")?,
            })?
            .into_changed()?;
            Ok("null".to_owned())
        }
        "usage" => to_json(&rt.block_on(async {
            match node {
                Some(node) => face_reads::resident_usage(node.clone()).await,
                None => crate::usage(root).await,
            }
        })?),
        // No `root`: a subscription is an account's, not an
        // installation's. And no `?` — every failure here is a reason
        // the person can act on, so it rides back as data.
        "quota" => to_json(&rt.block_on(crate::quota())),
        "seen_snapshot" => {
            let messages: Vec<crate::SeenMessage> = serde_json::from_value(
                args.get("messages")
                    .cloned()
                    .ok_or_else(|| "missing arg: messages".to_owned())?,
            )
            .map_err(|e| e.to_string())?;
            edit_session(arg("id")?, SessionEdit::SeenSnapshot(messages))
        }
        "seen" => {
            let at_ms = match args.get("at_ms") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    v.as_i64()
                        .ok_or_else(|| "invalid read timestamp".to_owned())?,
                ),
            };
            edit_session(arg("id")?, SessionEdit::Seen(at_ms))
        }
        "close_session" => {
            let id = SessionId(arg("id")?);
            rt.block_on(async {
                match node {
                    Some(node) => node.close_session_resident(id).await,
                    None => face_control::close(root, &id).await,
                }
            })?;
            Ok("null".to_owned())
        }
        // `title` must be present even when empty — an empty string is
        // the eraser (fall back to the derived title), and a missing
        // argument silently read as "" would turn a frontend typo into
        // renames that quietly erase.
        "rename_session" => edit_session(arg("id")?, SessionEdit::Rename(arg("title")?)),
        // Same shape and the same reason `title` is required above: a
        // missing argument read as "" would turn a frontend typo into a
        // rename that quietly erases.
        "rename_machine" => {
            let shown = edit_device(DeviceEdit::Rename {
                id: arg("id")?,
                name: arg("name")?,
            })?
            .into_text()?;
            serde_json::to_string(&shown).map_err(|e| e.to_string())
        }
        "post" => {
            let files: Vec<String> = match args.get("files") {
                Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
                None => Vec::new(),
            };
            to_json(&rt.block_on(Box::pin(crate::post_in(root, node, &arg("typed")?, &files)))?)
        }
        "pin_session" => edit_session(arg("id")?, SessionEdit::Pin(flag("on")?)),
        "pin_device" => {
            edit_device(DeviceEdit::Pin {
                machine: arg("machine")?,
                on: flag("on")?,
            })?
            .into_changed()?;
            Ok("null".to_owned())
        }
        "forget_device" => to_json(
            &edit_device(DeviceEdit::Forget {
                machine: arg("machine")?,
            })?
            .into_text()?,
        ),
        "set_watch" => {
            // A list of strings, read by position like `colors`; a
            // malformed entry is refused by name rather than dropped —
            // a path that silently vanished from the list would report
            // a save that took while a directory went unwatched.
            let paths: Vec<String> = match args.get("paths") {
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .map(|p| {
                        p.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| "a path is not a string".to_owned())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err("arg is not a list: paths".to_owned()),
            };
            to_json(
                &edit_device(DeviceEdit::Watch {
                    machine: arg("machine")?,
                    paths,
                })?
                .into_paths()?,
            )
        }
        "set_receive_dir" => to_json(
            &edit_device(DeviceEdit::ReceiveDir {
                machine: arg("machine")?,
                dir: arg("dir")?,
            })?
            .into_text()?,
        ),
        "relays" => to_json(&network(khor_node::face_network::Action::Relays)?.into_relays()?),
        "road_share" => to_json(&rt.block_on(crate::road_share_with(root, node.cloned()))?),
        "connections" => to_json(&rt.block_on(crate::connections_with(root, node.cloned()))?),
        "journal" => {
            let machine = arg("machine")?;
            let minutes = num("minutes")?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => face_reads::resident_journal(node.clone(), machine, minutes)
                        .await
                        .map(crate::journal_rows),
                    None => crate::journal(root, &machine, minutes).await,
                }
            })?)
        }
        "journal_report" => {
            let minutes = num("minutes")?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => {
                        khor_node::face_journal_report::resident(node.clone(), minutes).await
                    }
                    None => crate::journal_report(root, minutes).await,
                }
            })?)
        }
        "proxy_line" => {
            let port = match args.get("port") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    v.as_u64()
                        .and_then(|p| u16::try_from(p).ok())
                        .ok_or_else(|| "arg is not a port: port".to_owned())?,
                ),
            };
            to_json(&crate::proxy_line(&arg("machine")?, &arg("host")?, port))
        }
        "face_here" => {
            rt.block_on(crate::face_here_with(
                root,
                node.cloned(),
                matches!(args.get("visible"), Some(serde_json::Value::Bool(true))),
            ))?;
            Ok("null".to_owned())
        }
        "visit" => {
            rt.block_on(crate::visit_with(root, node.cloned(), &arg("machine")?))?;
            Ok("null".to_owned())
        }
        "rejoin_now" => {
            rt.block_on(crate::rejoin_now_with(
                root,
                node.cloned(),
                &arg("machine")?,
            ))?;
            Ok("null".to_owned())
        }
        "network_settings" => {
            to_json(&network(khor_node::face_network::Action::Settings)?.into_settings()?)
        }
        "set_network_policy" => {
            let policy = args
                .get("policy")
                .cloned()
                .ok_or("missing network policy")?;
            let policy = serde_json::from_value(policy)
                .map_err(|_| khor_catalog::msg::bad_network_configuration().to_owned())?;
            to_json(&network(khor_node::face_network::Action::Policy { policy })?.into_settings()?)
        }
        "import_network_profile" => to_json(
            &network(khor_node::face_network::Action::Import {
                input: arg("input")?,
                key: opt_str("key")?,
            })?
            .into_settings()?,
        ),
        "refresh_network_profile" => {
            to_json(&network(khor_node::face_network::Action::Refresh)?.into_settings()?)
        }
        "set_preferred_relay" => {
            let url = args.get("url").and_then(|v| v.as_str()).map(str::to_owned);
            network(khor_node::face_network::Action::Preferred { url })?.into_changed()?;
            Ok("null".to_owned())
        }
        "set_relays" => {
            // Read by position and refused by name, the same as `paths`
            // above and for a sharper version of the same reason: a
            // relay is only consulted after a hole punch has already
            // failed, so an entry dropped on the way in shows up weeks
            // later as「有时候连不上」and points at the network.
            let wants: Vec<crate::RelayWant> = match args.get("relays") {
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .map(|u| {
                        serde_json::from_value(u.clone())
                            .map_err(|_| "a relay is not {url, token}".to_owned())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err("arg is not a list: relays".to_owned()),
            };
            to_json(
                &network(khor_node::face_network::Action::SetRelays {
                    wants,
                    only_mine: flag("only_mine")?,
                })?
                .into_relays()?,
            )
        }
        "face_choices" => {
            let machine = opt_str("machine")?.unwrap_or_default();
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => {
                        khor_node::face_reads::resident_face_choices(node.clone(), machine).await
                    }
                    None => crate::face_choices(root, &machine).await,
                }
            })?)
        }
        "restyle" => {
            network(khor_node::face_network::Action::Restyle {
                machine: opt_str("machine")?.unwrap_or_default(),
                colors: opt_colors()?,
                variant: opt_str("variant")?,
                shape: opt_str("shape")?,
            })?
            .into_changed()?;
            Ok("null".to_owned())
        }
        "agent_recognition" => to_json(&rt.block_on(crate::agent_recognition_in(
            root,
            node,
            &arg("machine")?,
            &arg("action")?,
            opt_str("agent")?.as_deref(),
        ))?),
        "attachment_begin" => {
            let kind =
                serde_json::from_value(args.get("kind").cloned().ok_or("missing arg: kind")?)
                    .map_err(|e| format!("invalid attachment kind: {e}"))?;
            to_json(&crate::attachment_begin(root, &arg("id")?, kind)?)
        }
        "chat_open" => {
            let id = arg("id")?;
            let lease = arg("lease")?;
            let opened = match (node, &rt) {
                (Some(node), RuntimeDriver::Handle(runtime)) => {
                    crate::chat::chat_open_in(node, runtime, &id, &lease)
                }
                _ => crate::chat::chat_open(root, &id, &lease),
            };
            to_json(&opened?)
        }
        "session_content" => to_json(&rt.block_on(Box::pin(crate::chat::session_content_in(
            content,
            &arg("id")?,
            &arg("locator")?,
        )))?),
        "history_begin" => to_json(&rt.block_on(Box::pin(crate::chat::history_begin_in(
            content,
            &arg("id")?,
            &arg("binding")?,
        )))?),
        "history_cancel" => {
            rt.block_on(Box::pin(crate::chat::history_cancel_in(
                content,
                &arg("id")?,
                &arg("binding")?,
                &arg("requestKey")?,
            )))?;
            Ok("null".to_owned())
        }
        "history_seek" => to_json(
            &rt.block_on(Box::pin(crate::chat::history_seek_in(
                content,
                &arg("id")?,
                &arg("binding")?,
                &arg("cursor")?,
                args.get("fraction")
                    .and_then(serde_json::Value::as_f64)
                    .ok_or("invalid history seek fraction")?,
                &arg("requestKey")?,
            )))?,
        ),
        "history_record" => to_json(&rt.block_on(Box::pin(crate::chat::history_record_in(
            content,
            &arg("id")?,
            &arg("binding")?,
            &arg("cursor")?,
            num("from")?,
            &arg("requestKey")?,
        )))?),
        "history_export_start" => to_json(&crate::history_export::start_in(
            root,
            node,
            &arg("transfer")?,
            &arg("id")?,
            &arg("binding")?,
            &arg("cursor")?,
            num("start")?,
            num("end")?,
        )?),
        "history_projection" => to_json(&rt.block_on(crate::chat::history_projection(
            content.root(),
            &arg("id")?,
            &arg("binding")?,
            &arg("requestKey")?,
            &arg("cursor")?,
            num("start")?,
            num("end")?,
            opt_str("scaffold")?,
        ))?),
        "history_page" => to_json(
            &rt.block_on(Box::pin(crate::chat::history_page_in(
                content,
                &arg("id")?,
                &arg("binding")?,
                opt_str("cursor")?.as_deref(),
                args.get("newer")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
                &arg("requestKey")?,
            )))?,
        ),
        "chat_poll" => to_json(&crate::chat::chat_poll(
            root,
            &arg("id")?,
            &arg("lease")?,
            num("since")?,
        )?),
        // The bridge answers one request at a time: a held wait would
        // hold every other call behind it, so it is the poll here.
        "chat_wait" => to_json(&crate::chat::chat_poll(
            root,
            &arg("id")?,
            &arg("lease")?,
            num("since")?,
        )?),
        // Files already on this machine (a drop's or a picker's paths),
        // put where the conversation's machine keeps files (round CHAT).
        "chat_put_paths" => {
            let paths: Vec<String> = match args.get("paths") {
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .filter_map(|p| p.as_str().map(str::to_owned))
                    .collect(),
                _ => return Err("missing list arg: paths".to_owned()),
            };
            to_json(&crate::chat::chat_put_paths_in(
                root,
                transfer,
                &arg("id")?,
                &arg("lease")?,
                &paths,
                opt_str("into")?.as_deref().unwrap_or(""),
            )?)
        }
        "chat_say" => {
            // `images` absent is the ordinary turn. Read as an array of
            // `[mime, base64]` pairs rather than an object so the two
            // ends agree by position, the way everything else here
            // does.
            let images: Vec<(String, String)> = match args.get("images") {
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .filter_map(|p| {
                        let pair = p.as_array()?;
                        Some((
                            pair.first()?.as_str()?.to_owned(),
                            pair.get(1)?.as_str()?.to_owned(),
                        ))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let files: Vec<(String, String)> = match args.get("files") {
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .filter_map(|p| {
                        let pair = p.as_array()?;
                        Some((
                            pair.first()?.as_str()?.to_owned(),
                            pair.get(1)?.as_str()?.to_owned(),
                        ))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            // **Handed to a thread**: the bridge answers one request at a
            // time, and a turn carrying photos to a far machine takes as
            // long as the road does — every poll behind it would wait.
            // How it went reaches the face on the conversation itself:
            // the batch's `sending`, and an `Unsent` frame if it did not
            // go (`chat::chat_say_with`).
            let (id, text) = (arg("id")?, arg("text")?);
            let token = match args.get("token") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(token)) => Some(token.clone()),
                _ => return Err("token must be a string or null".into()),
            };
            let pending = crate::chat::submit_say_with_token(
                root,
                &id,
                &arg("lease")?,
                text,
                images,
                files,
                token,
            )?;
            std::thread::spawn(move || {
                let _ = pending.wait();
            });
            Ok("null".to_owned())
        }
        "chat_answer" => {
            crate::chat::chat_answer(
                root,
                &arg("id")?,
                &arg("lease")?,
                num("ask")?,
                opt_str("option")?,
            )?;
            Ok("null".to_owned())
        }
        "page_icons" => to_json(&crate::web::page_icons(root)),
        "page_icon" => to_json(&rt.block_on(crate::web::page_icon(
            root,
            &arg("url")?,
            &opt_str("proxy")?.unwrap_or_default(),
        ))?),
        "open_link" => {
            crate::web::open_link(&arg("url")?)?;
            Ok("null".to_owned())
        }
        "chat_stop" => {
            crate::chat::chat_stop(root, &arg("id")?, &arg("lease")?)?;
            Ok("null".to_owned())
        }
        "chat_set_mode" => {
            crate::chat::chat_set_mode(root, &arg("id")?, &arg("lease")?, &arg("mode")?)?;
            Ok("null".to_owned())
        }
        // `value` is handed over as it came — a string or a bool — and
        // sorted by shape one layer down, where the two shapes are
        // named (`chat::chat_set_option`).
        "chat_respond" => {
            crate::chat::chat_respond(
                root,
                &arg("id")?,
                &arg("lease")?,
                num("ask")?,
                args.get("response").ok_or("missing response")?,
            )?;
            Ok("null".into())
        }
        "chat_control" => {
            crate::chat::chat_control(
                root,
                &arg("id")?,
                &arg("lease")?,
                &arg("token")?,
                &arg("operation")?,
                args.get("payload").unwrap_or(&serde_json::Value::Null),
            )?;
            Ok("null".into())
        }
        "chat_set_option" => {
            let value = args
                .get("value")
                .ok_or_else(|| "missing arg: value".to_owned())?;
            crate::chat::chat_set_option(
                root,
                &arg("id")?,
                &arg("lease")?,
                &arg("option")?,
                value,
            )?;
            Ok("null".to_owned())
        }
        "chat_capture" => {
            crate::chat::chat_capture(root, &arg("id")?, &arg("lease")?, &arg("token")?)?;
            Ok("null".to_owned())
        }
        "chat_leave" => {
            crate::chat::chat_leave(root, &arg("id")?, &arg("lease")?)?;
            Ok("null".to_owned())
        }
        "ls" => to_json(&rt.block_on(Box::pin(crate::files::ls_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        )))?),
        "pull" => to_json(&rt.block_on(Box::pin(crate::files::pull_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        )))?),
        "file_handoff_start" => to_json(&crate::file_handoff::start_in(
            root,
            node,
            &arg("id")?,
            &arg("machine")?,
            &arg("path")?,
        )?),
        "file_handoff_state" => to_json(&crate::file_handoff::state(root, &arg("id")?)?),
        "file_handoff_cancel" => {
            crate::file_handoff::cancel(root, &arg("id")?)?;
            Ok("null".to_owned())
        }
        "pull_temp" => to_json(&rt.block_on(Box::pin(crate::files::pull_temp_in(
            root,
            file_node,
            &arg("machine")?,
            &arg("path")?,
        )))?),
        "remove" | "mkdir" | "touch" | "rename_path" => {
            let machine = opt_str("machine")?.unwrap_or_default();
            let edit = match cmd {
                "remove" => DirectoryEdit::Remove(str_arg("path")?),
                "mkdir" => DirectoryEdit::Mkdir(str_arg("path")?),
                "touch" => DirectoryEdit::Touch(str_arg("path")?),
                _ => DirectoryEdit::Rename {
                    from: str_arg("from")?,
                    to: str_arg("to")?,
                },
            };
            rt.block_on(Box::pin(async {
                FileClient::open_with_node(root, file_node)
                    .await?
                    .edit_directory(&machine, edit)
                    .await
            }))?;
            Ok("null".to_owned())
        }
        // Opening a path or a page **on the machine that holds it**,
        // which is what tells this apart from `open_link` below: that
        // one opens on the machine the face is running on.
        "launch" => {
            rt.block_on(Box::pin(crate::files::launch_in(
                root,
                node,
                &opt_str("machine")?.unwrap_or_default(),
                &arg("target")?,
            )))?;
            Ok("null".to_owned())
        }
        // Looking for words under one directory on one machine. A read:
        // it walks that machine's project and writes nothing anywhere.
        "search" => to_json(&rt.block_on(Box::pin(crate::files::search_in(
            root,
            node,
            &opt_str("machine")?.unwrap_or_default(),
            &arg("dir")?,
            &arg("query")?,
        )))?),
        // Whether this machine has a bin at all — asked rather than
        // guessed from the browser (`files::trash_here`).
        "trash_here" => to_json(&crate::files::trash_here()),
        // Finder with the file selected, this machine only (round CHAT).
        "reveal_here" => to_json(&crate::files::reveal_here()),
        "reveal" => {
            crate::files::reveal(&arg("path")?)?;
            to_json(&())
        }
        // Whether this browser draws PDFs itself — asked for
        // `trash_here`'s reason, never read off `navigator`.
        "pdf_here" => to_json(&crate::files::pdf_here()),
        "term_open" => {
            // `history` is a newer face's (item 56); an older one says nothing.
            let history = args
                .get("history")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(u32::MAX as u64) as u32;
            let id = arg("id")?;
            let lease = arg("lease")?;
            let cols = num("cols")? as u16;
            let rows = num("rows")? as u16;
            let status = match (node, &rt) {
                (Some(node), RuntimeDriver::Handle(runtime)) => crate::term::term_open_status_in(
                    node, runtime, &id, &lease, cols, rows, history,
                ),
                _ => crate::term::term_open_status(root, &id, &lease, cols, rows, history),
            };
            to_json(&status?)
        }
        "term_attach" => to_json(&crate::term::term_attach(
            root,
            &arg("id")?,
            &arg("lease")?,
        )?),
        "term_ready" => {
            crate::term::term_ready(root, &arg("id")?, &arg("lease")?)?;
            to_json(&())
        }
        // A dead terminal row's page (P5-SHELL): its last screen or its
        // commands. A read.
        "term_ended" => to_json(&rt.block_on(crate::term::ended_in(root, node, &arg("id")?))?),
        "term_stream" => to_json(&crate::term::term_stream(
            root,
            &arg("id")?,
            &arg("lease")?,
            num("since")?,
        )?),
        // A machine's commands, searched (roadmap 2.6). A read.
        "term_history" => to_json(&rt.block_on(crate::term::history_in(
            root,
            node,
            &opt_str("machine")?.unwrap_or_default(),
            &arg("text")?,
            &arg("dir")?,
            flag("failed")?,
        ))?),
        // A tmux row's front pane history (item 31); `since` is the
        // anchor the last answer gave, or absent for all of it.
        "term_pane_history" => {
            let since = match args.get("since") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    serde_json::from_value(v.clone())
                        .map_err(|e| format!("arg is not an anchor: since ({e})"))?,
                ),
            };
            to_json(&rt.block_on(crate::term::pane_history_in(
                root,
                node,
                &arg("id")?,
                &arg("lease")?,
                since,
            ))?)
        }
        // ⌘K kept by the feed and the host's ring (term-attach).
        "term_forget" => to_json(&crate::term::term_forget(
            root,
            &arg("id")?,
            &arg("lease")?,
            flag("redraw")?,
        )?),
        // A tmux row's prompts, moved between by tmux (item 21).
        "term_prompt" => to_json(&rt.block_on(crate::term::prompt_in(
            root,
            node,
            &arg("id")?,
            &arg("lease")?,
            flag("up")?,
        ))?),
        // The wheel over a shell's own tmux client (item 58).
        "term_scroll" => {
            // Signed: up is positive.
            let rows = args
                .get("rows")
                .and_then(|v| v.as_i64())
                .ok_or("missing number arg: rows")?;
            to_json(&rt.block_on(crate::term::scroll_in(
                root,
                node,
                &arg("id")?,
                &arg("lease")?,
                rows.clamp(-1000, 1000) as i32,
            ))?)
        }
        // The bridge answers one request at a time, so it never holds one
        // open: here a wait is the stream's answer as it stands.
        "term_wait" => to_json(&crate::term::term_stream(
            root,
            &arg("id")?,
            &arg("lease")?,
            num("since")?,
        )?),
        "term_key" => {
            crate::term::term_key(root, &arg("id")?, &arg("lease")?, arg("keys")?.into_bytes())?;
            Ok("null".to_owned())
        }
        "term_drop_items" => {
            let items: Vec<crate::term::DropItem> = serde_json::from_value(
                args.get("items")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null),
            )
            .map_err(|e| e.to_string())?;
            to_json(&crate::term::term_drop_items_in(
                root,
                transfer,
                &arg("id")?,
                &arg("lease")?,
                &items,
                args.get("into").and_then(|v| v.as_str()),
            ))
        }
        "term_drop_folder" => {
            let dirs: Vec<String> = serde_json::from_value(
                args.get("dirs")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            )
            .map_err(|e| e.to_string())?;
            to_json(&crate::term::term_drop_folder(root, &arg("name")?, &dirs)?)
        }
        "term_drop_forget" => {
            let paths: Vec<String> = serde_json::from_value(
                args.get("paths")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([])),
            )
            .map_err(|e| e.to_string())?;
            crate::term::term_drop_forget(root, &paths);
            to_json(&())
        }
        "term_drop" => {
            let paths: Vec<String> = args
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let from = args.get("from").and_then(|v| v.as_str());
            let into = args.get("into").and_then(|v| v.as_str());
            to_json(&crate::term::term_drop_in(
                root,
                transfer,
                &arg("id")?,
                &arg("lease")?,
                &paths,
                from,
                into,
            ))
        }
        "term_drop_progress" => to_json(&crate::term::term_drop_progress(
            root,
            &arg("id")?,
            &arg("lease")?,
        )?),
        // The pill's × while files go in (item 71). Behind the bridge it
        // reaches a drop under way because `term_drop` runs on a thread
        // of its own there (`bin/bridge.rs`).
        "term_drop_cancel" => {
            let staged: Vec<String> = args
                .get("staged")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            crate::term::term_drop_cancel(root, &arg("id")?, &arg("lease")?, &staged)?;
            Ok("null".to_owned())
        }
        "term_resize" => {
            crate::term::term_resize(
                root,
                &arg("id")?,
                &arg("lease")?,
                num("cols")? as u16,
                num("rows")? as u16,
            )?;
            Ok("null".to_owned())
        }
        "term_leave" => {
            crate::term::term_leave(root, &arg("id")?, &arg("lease")?)?;
            Ok("null".to_owned())
        }
        // Where this person has been, one kind at a time — the two
        // landings never show each other's places (`crate::recents`).
        "recents" => {
            let kind = arg("kind")?;
            let limit = num("limit")? as usize;
            let rows = match node {
                Some(node) => rt.block_on(with_resident_deadline(
                    face_places::resident_recents(
                        node.clone(),
                        crate::recents::kind_of(&kind)?,
                        limit,
                    ),
                    snapshot_timeout,
                ))?,
                None => rt.block_on(crate::recents::recents(root, &kind, limit))?,
            };
            to_json(&rows)
        }
        "recent_visit" => {
            let kind = crate::recents::kind_of(&arg("kind")?)?.as_str().to_owned();
            edit_place(PlaceEdit::Visit {
                kind,
                machine: arg("machine")?,
                place: arg("place")?,
                session: opt_str("session")?,
            })
        }
        "forget_recent" => {
            let kind = crate::recents::kind_of(&arg("kind")?)?.as_str().to_owned();
            if let Some(device) = opt_str("device")? {
                edit_place(PlaceEdit::ForgetByDevice {
                    kind,
                    device,
                    place: arg("place")?,
                })
            } else {
                edit_place(PlaceEdit::Forget {
                    kind,
                    machine: arg("machine")?,
                    place: arg("place")?,
                })
            }
        }
        // The other half of that: giving the borrow back. Both roads need
        // it — the bridge opens real borrows, so a bridge that could not
        // close them would leak a proxy port per page it ever opened.
        "close_web" => {
            rt.block_on(crate::web::drop_web_borrow_in(root, node, &arg("session")?))?;
            Ok("null".to_owned())
        }
        // The page commands, for the bridge's half of them. There is no
        // window here to parent a webview to, so `open_page` answers the
        // borrow and stops, and the ones that only move a webview around
        // have nothing to move. **Answering rather than refusing** keeps the bridge and
        // the app equivalent for everything a gate can reach: a refusal
        // would make every gate that walks the browsing landing red for
        // a reason that is about the bridge, not about the product.
        // **An empty machine is 「go direct」** — this machine's own network,
        // no borrow — and the app answers it with an empty borrow without
        // asking the node (`src-tauri` `open_page`). The bridge asked the
        // node to borrow from a machine named "" and printed its refusal
        // on every page opened here; it answers the same as the app now.
        "open_page" => {
            let machine = arg("machine")?;
            if machine.is_empty() {
                to_json(&crate::web::WebBorrow {
                    session: String::new(),
                    addr: String::new(),
                })
            } else {
                to_json(&rt.block_on(crate::web::borrow_web_in(root, node, &machine))?)
            }
        }
        "page_state" => {
            let _tab = arg("tab")?;
            to_json(&Option::<crate::web::PageNavigationState>::None)
        }
        // `page_deck` is the iPhone's native deck over its page (UX-13);
        // here there is neither, so it is answered like the other moves.
        "move_page" | "hide_page" | "close_page" | "show_page" | "page_step" | "page_deck"
        | "page_ground" => Ok("null".to_owned()),
        "takeover" => {
            rt.block_on(crate::takeover_in(root, node, &arg("id")?, false))?;
            Ok("null".to_owned())
        }
        "takeover_term" => {
            rt.block_on(crate::takeover_in(root, node, &arg("id")?, true))?;
            Ok("null".to_owned())
        }
        "open_session" => {
            let start = AgentStart {
                dir: arg("dir")?,
                title: opt_str("title")?.unwrap_or_default(),
                form: arg("form")?,
                agent: opt_str("agent")?.unwrap_or_default(),
            };
            let machine = opt_str("machine")?.unwrap_or_default();
            let token = opt_str("token")?;
            let id = rt.block_on(async {
                match node {
                    Some(node) => {
                        node.open_agent_resident(&machine, start, token.as_deref())
                            .await
                    }
                    None => face_control::open_agent(root, &machine, start, token.as_deref()).await,
                }
            })?;
            to_json(&id.0)
        }
        "launch_presets" => to_json(&crate::launch::list(root)?),
        "launch_preset_save" => to_json(&crate::launch::save(
            root,
            serde_json::from_value(args.get("preset").cloned().ok_or("missing preset")?)
                .map_err(|e| e.to_string())?,
        )?),
        "launch_preset_delete" => to_json(&crate::launch::remove(root, &arg("id")?)?),
        "open_shell" => {
            let machine = arg("machine")?;
            let start = crate::shell_start(
                &arg("cwd")?,
                &arg("command")?,
                &opt_str("title")?.unwrap_or_default(),
                args.get("cols")
                    .and_then(|v| v.as_u64())
                    .zip(args.get("rows").and_then(|v| v.as_u64()))
                    .map(|(c, r)| (c.min(500) as u16, r.min(200) as u16)),
                &arg("token")?,
                serde_json::from_value(args.get("shell").cloned().unwrap_or_default())
                    .map_err(|error| error.to_string())?,
            );
            let id = rt.block_on(async {
                match node {
                    Some(node) => node.open_shell_resident(&machine, start).await,
                    None => face_control::open_shell(root, &machine, start).await,
                }
            })?;
            to_json(&id.0)
        }
        "open_on" => to_json(&rt.block_on(Box::pin(crate::open_term_on_in(
            root,
            node,
            &arg("machine")?,
            &opt_str("title")?.unwrap_or_default(),
            &opt_str("cwd")?.unwrap_or_default(),
            // The face's terminal size, when it sends one: both or none.
            match (
                args.get("cols").and_then(|v| v.as_u64()),
                args.get("rows").and_then(|v| v.as_u64()),
            ) {
                (Some(c), Some(r)) => {
                    Some((c.min(u16::MAX as u64) as u16, r.min(u16::MAX as u64) as u16))
                }
                _ => None,
            },
            opt_str("token")?.as_deref(),
        )))?),
        "machine_log" => {
            to_json(&rt.block_on(Box::pin(crate::machine_log_in(root, node, &arg("id")?)))?)
        }
        "retry_transfer" => {
            to_json(&rt.block_on(Box::pin(crate::retry_transfer_in(root, node, &arg("msg")?)))?)
        }
        "stop_transfer" => {
            to_json(&rt.block_on(Box::pin(crate::stop_transfer_in(root, node, &arg("msg")?)))?)
        }
        "agents" => to_json(&rt.block_on(async {
            match node {
                Some(node) => Ok(crate::agent_rows(
                    face_reads::resident_agents(node.clone()).await?,
                )),
                None => crate::agents(root).await,
            }
        })?),
        // The shipped ACP registry snapshot, and when it was taken.
        // Two arms rather than one object because the list is 40 rows
        // and the provenance is three scalars — a face redraws the
        // first on every keystroke of its filter and the second never.
        "agents_known" => to_json(&crate::agents::agents_known()),
        "agents_known_taken" => to_json(&crate::agents::agents_known_taken()),
        // **What this machine has, not what khor knows about.** No store
        // and no process: the node's own module explains why this is a
        // lookup rather than a probe, and a page opened to find out why
        // something is broken must not need that thing to work first.
        "agent_fleet" => to_json(&crate::agents::agent_fleet()),
        // **By id, never by argv.** The command is looked up on this
        // side (`Node::register_known_agent`); an arm that accepted the
        // argv would be an arm that spawns whatever it is handed, and
        // this table's second caller is a listener a phone opens.
        "register_known_agent" => {
            rt.block_on(Box::pin(crate::agents::register_known_in(
                root,
                node,
                &arg("id")?,
            )))?;
            Ok("null".to_owned())
        }
        // **These two are the same question and must stay two arms.**
        // `agent_seen` reads what was recorded (0.017s); `agent_ask`
        // starts the agent to ask it (1.5s warm, 5.64s cold). One arm with a
        // flag would put the expensive one a typo away from a poll, and
        // the whole judgment here is that asking only ever happens
        // behind something a person did.
        "agent_seen" => to_json(&rt.block_on(Box::pin(crate::agents::agent_seen_in(
            root,
            node,
            &arg("name")?,
        )))?),
        "agent_ask" => to_json(&rt.block_on(Box::pin(crate::agents::agent_ask_in(
            root,
            node,
            &arg("name")?,
        )))?),
        // Not `open_session` with a flag: a conversation that exists
        // brings its own directory and its own name, so the wizard's
        // answers do not apply to it (`agents::resume_session`).
        // 导入 (docs/SHELL.md 第八轮): the candidates, and bringing some
        // onto the list. `ids` in the order the person picked them.
        // 全局搜索 (docs/SHELL.md 第十轮): one word, the node's own list.
        "find" => {
            let word = arg("word")?;
            let rows = match node {
                Some(node) => rt.block_on(with_resident_deadline(
                    face_reads::resident_find(node.clone(), word),
                    snapshot_timeout,
                ))?,
                None => rt.block_on(crate::find(root, &word))?,
            };
            to_json(&rows)
        }
        "session_import" => {
            let home = arg("home")?;
            let action =
                serde_json::from_value(args.get("action").ok_or("missing import action")?.clone())
                    .map_err(|error| error.to_string())?;
            let reply = rt.block_on(async {
                match node {
                    Some(node) => node.session_import_on(&home, action).await,
                    None => crate::import::session_import(root, &home, action).await,
                }
            })?;
            to_json(&reply)
        }
        "import_candidates" => {
            let rows = rt.block_on(async {
                match node {
                    Some(node) => {
                        with_resident_deadline(
                            khor_node::face_import::resident_candidates(node.clone()),
                            || {
                                khor_catalog::msg::serve_op_timed_out(
                                    "FaceImportCandidates",
                                    khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                                )
                            },
                        )
                        .await
                    }
                    None => crate::import::import_candidates(root).await,
                }
            })?;
            to_json(&rows)
        }
        "import_sessions" => {
            let ids: Vec<String> = args
                .get("ids")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "missing arg: ids".to_owned())?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let imported = rt.block_on(async {
                match node {
                    Some(node) => tokio::time::timeout(
                        khor_node::ipc::DEADLINE_SLOW,
                        khor_node::face_import::resident_import(node.clone(), ids),
                    )
                    .await
                    .map_err(|_| {
                        khor_catalog::msg::import_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceImportSessions",
                                khor_node::ipc::DEADLINE_SLOW.as_secs(),
                            ),
                        )
                    })?,
                    None => crate::import::import_sessions(root, &ids).await,
                }
            })?;
            to_json(&imported)
        }
        "resume_session" => to_json(&rt.block_on(Box::pin(crate::agents::resume_session_in(
            root,
            node,
            &arg("agent")?,
            &arg("session")?,
        )))?),
        // **One message into a conversation the vendor keeps** — no node,
        // no host: Codex's daemon takes it, and its receipt or refusal is
        // the answer. `khor agents tell` runs the same function.
        "dsh_sessions" => to_json(&crate::agents::dsh_conversations()),
        // One DSH conversation, line by line — the same reader the CLI's
        // `agents dsh <session>` prints from.
        "dsh_transcript" => to_json(&crate::agents::dsh_transcript(&arg("id")?)?),
        "native_resume_argv" => to_json(&crate::agents::native_resume_argv(
            &arg("agent")?,
            &arg("id")?,
        )?),
        "native_send" => to_json(&crate::agents::native_send(
            &arg("agent")?,
            &arg("id")?,
            &arg("text")?,
            // **Where the vendor expects to stand.** DSH refuses a session
            // adopted by `--session-id` from any other directory, so the
            // face passes the row's recorded place.
            opt_str("cwd")?.as_deref(),
        )?),
        "session_recovery" => {
            let home = arg("home_id")?;
            let id = arg("id")?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => crate::agents::session_recovery_with(node, &home, &id).await,
                    None => crate::agents::session_recovery(root, &home, &id).await,
                }
            })?)
        }
        "recover_session" => {
            let home_id = arg("home_id")?;
            let id = arg("id")?;
            let expected_run = opt_str("expected_run")?;
            let token: crate::agents::RecoveryToken = serde_json::from_value(
                args.get("token")
                    .cloned()
                    .ok_or_else(|| "missing arg: token".to_owned())?,
            )
            .map_err(|error| format!("invalid recovery token: {error}"))?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => {
                        crate::agents::recover_session_with(
                            node,
                            &home_id,
                            &id,
                            expected_run.as_deref(),
                            token,
                        )
                        .await
                    }
                    None => {
                        crate::agents::recover_session(
                            root,
                            &home_id,
                            &id,
                            expected_run.as_deref(),
                            token,
                        )
                        .await
                    }
                }
            })?)
        }
        "new_shell_run" => {
            let home_id = arg("home_id")?;
            let id = arg("id")?;
            let expected_run = opt_str("expected_run")?;
            let cwd = opt_str("cwd")?;
            let token: crate::agents::RecoveryToken = serde_json::from_value(
                args.get("token")
                    .cloned()
                    .ok_or_else(|| "missing arg: token".to_owned())?,
            )
            .map_err(|error| format!("invalid recovery token: {error}"))?;
            to_json(&rt.block_on(async {
                match node {
                    Some(node) => {
                        crate::agents::new_shell_run_with(
                            node,
                            &home_id,
                            &id,
                            expected_run.as_deref(),
                            token,
                            cwd.as_deref(),
                        )
                        .await
                    }
                    None => {
                        crate::agents::new_shell_run(
                            root,
                            &home_id,
                            &id,
                            expected_run.as_deref(),
                            token,
                            cwd.as_deref(),
                        )
                        .await
                    }
                }
            })?)
        }
        // 安全 (docs/MORE.md). The lock is a local preference read
        // straight off the store, so none of these opens a node except
        // the reset, which needs this machine's name.
        "lock_state" => to_json(&crate::lock_state(root)),
        "set_lock" => to_json(&crate::set_lock(root, flag("on")?)?),
        "set_lock_pin" => to_json(&crate::set_lock_pin(root, &arg("pin")?)?),
        "set_lock_timeout" => to_json(&crate::set_lock_timeout(root, num("minutes")? as u32)?),
        // **A wrong PIN answers `false`, not an error.** Only khor being
        // unable to read its own record is a refusal.
        "unlock" => to_json(&crate::unlock(root, &arg("pin")?)?),
        "web_key" => to_json(&crate::web_key(root)?),
        "rotate_web_key" => to_json(&crate::rotate_web_key(root)?),
        "reset_identity" => {
            match node {
                Some(node) => rt.block_on(Box::pin(node.reset_identity(&arg("name")?)))?,
                None => crate::reset_identity(root, &arg("name")?)?,
            }
            Ok("null".to_owned())
        }
        // 诊断 (docs/MORE.md). Fourteen checks, each under its original
        // three-second budget, using the existing identity owner.
        "doctor" => to_json(&rt.block_on(crate::doctor_with(root, node))?),
        // …and one check's remedy, by the check's own key.
        "doctor_fix" => to_json(&rt.block_on(crate::doctor_fix_with(root, node, &arg("key")?))?),
        // Which khor this is and which store it is talking to. No node
        // is opened (`crate::about`), which is why it answers on a
        // machine whose store refuses — the moment the answer matters
        // most.
        "about" => to_json(&crate::about(root)),
        // 设置 (docs/MORE.md). Like the lock, a local preference read
        // straight off the store — no node is opened by either arm.
        "config" => to_json(&crate::config_rows(root)),
        "set_config" => to_json(&crate::set_config(root, &arg("name")?, &arg("value")?)?),
        "invite" => to_json(&rt.block_on(crate::invite_with(root, node))?),
        // 加入网络's 扫码 (docs/IOS.md 第三步): whether this face can read
        // a pairing ticket's QR code with a camera. **A browser cannot**
        // — the scanner is the phone app's (`tauri-plugin-barcode-
        // scanner`), and the app answers for itself — so every HTTP skin
        // answers no, and the face draws no entry rather than one that
        // refuses (the step-2 rule: absent, not refused).
        "scanner_here" => to_json(&false),
        // 待批 (docs/CONNECT.md 根不在场): who waits for the root holder,
        // and the holder's one act on them. `approve` pushes the roster,
        // so it dials — async for `pair`'s reason.
        "pending_list" => to_json(&rt.block_on(crate::waiting_with(root, node))?),
        "approve" => to_json(&rt.block_on(crate::approve_with(root, node, &arg("machine")?))?),
        // The root's words are not served here — `root_words` is app-only
        // (`tests/command_tables.rs`). The first-start prompt's two
        // questions (`root_unshown`, `root_words_seen`) went with the
        // prompt on 2026-10-01: the words are on demand.
        "pair" => {
            let ticket = arg("ticket")?;
            let name = match node {
                Some(node) => rt.block_on(khor_node::face_trust::pair_owned(node.clone(), ticket)),
                None => rt.block_on(crate::pair(root, &ticket)),
            }?;
            to_json(&name)
        }
        // 下拉刷新 (the redesign): a sync round with every machine, now.
        // Async for `pair`'s reason: it dials.
        "sync_now" => {
            let outcomes = match node {
                Some(node) => rt
                    .block_on(khor_node::face_trust::sync_owned(node.clone()))
                    .map(crate::sync_outcomes),
                None => rt.block_on(crate::sync_now(root)),
            }?;
            to_json(&outcomes)
        }
        // 离开这张网 (docs/MORE.md 离开). Async for `pair`'s reason: it
        // goes out over the wire before it touches this disk.
        "leave" => to_json(&rt.block_on(crate::leave_with(root, node, &arg("machine")?))?),
        // 暂停 / 接回来 (docs/MORE.md 暂停). No runtime: it writes one
        // small file, and the resident serve is what reads it.
        "set_paused" => {
            crate::set_paused(root, flag("on")?)?;
            to_json(&crate::about(root))
        }
        // 按机器暂停 (SHELL.md 第五轮 第 3 条): one other machine, by name.
        // Answers the sentence; the row's grey comes from the next
        // device list, which reads the same file.
        "set_machine_paused" => to_json(
            &edit_device(DeviceEdit::Pause {
                machine: arg("machine")?,
                on: flag("on")?,
            })?
            .into_text()?,
        ),
        other => Err(format!("no such command: {other}")),
    }
}

#[cfg(test)]
#[path = "api/watch_bridge_tests.rs"]
mod watch_bridge_tests;

#[cfg(test)]
#[path = "api/file_text_json_tests.rs"]
mod file_text_json_tests;

fn file_text_json(file: &crate::files::FileText) -> Result<String, String> {
    // A whole text fragment can fill serde_json's growing buffer exactly;
    // its closing quote and metadata then double a multi-MiB allocation.
    // Reserve ordinary metadata room first. Escaped text still grows normally.
    let mut bytes = Vec::with_capacity(file.text.len().saturating_add(256));
    serde_json::to_writer(&mut bytes, file).map_err(|error| error.to_string())?;
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}
