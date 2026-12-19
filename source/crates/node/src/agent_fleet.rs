//! What agents this machine actually has, beside what khor knows about.
//!
//! `agents::known` is a snapshot of the ACP registry: *khor knows an argv
//! that starts this thing*. This answers the question a person asks
//! first — **which of them are on this machine, where, and what can khor
//! do with each** — and the two must not be folded together. A registry
//! entry exists whether or not anything is installed, and an installed
//! agent may not be in that registry at all: DSH is on this machine and
//! has never been an ACP entry.
//!
//! # Detection is a lookup, not a probe
//!
//! Nothing here starts an agent. Running 10 CLIs to find out whether they
//! answer would cost seconds on every open of the page, and most of them
//! refuse to do anything until somebody logs in — the registry's own probe
//! notes 19 of 32 doing exactly that. So a row is built from two facts a
//! filesystem can answer: **is the program on this machine's `PATH` (or in
//! a directory its installer uses)**, and **does its configuration home
//! exist**. A row that says "not installed" is reporting a lookup that
//! failed, not an agent that cannot be spoken to.
//!
//! # Roads, in the order they are preferred
//!
//! `builtin` — khor's own shim (`_codexagent` → `codex app-server`), no
//! npm. `native-acp` — the tool ships ACP itself (`gemini --acp`), no npm.
//! `registry-acp` — an adapter run through a package runner, which is the
//! only road that needs one. `terminal` — the floor: any program can be
//! typed into a session, and that is what remains true for every agent
//! that has no protocol at all.
//!
//! Capabilities are claimed only where this codebase can deliver them
//! today. A missing capability is not "khor cannot talk to it": it is
//! "khor has no road built yet", and the row says which.

use serde::Serialize;
use std::path::Path;

/// The package runner khor would use for registry adapters.
///
/// **`npx` only, for now.** The launcher hands a registry entry's argv to
/// the agent unchanged (`Node::agent_launch`), and every such argv begins
/// with `npx`; a machine with `pnpm` but no `npx` would therefore be told
/// "this road works" and fail at spawn. Listing only the runner the
/// launcher actually uses keeps the answer true. Adding `pnpm dlx` here
/// means teaching the launcher to rewrite that first word first — the
/// independent review found this inconsistency before it shipped.
const RUNNERS: &[(&str, &str)] = &[("npx", "npx")];

/// One agent khor knows how to find, and the roads to it.
struct Known {
    /// The ACP registry's id where one exists; otherwise the word a person
    /// types. It is the row's identity everywhere.
    id: &'static str,
    name: &'static str,
    /// The program name a shell would resolve.
    command: &'static str,
    /// Directories the program may sit in, relative to home. Installers
    /// that do not put their binary on `PATH` live here.
    program_dirs: &'static [&'static str],
    /// Directories whose **children** are version directories holding the
    /// program (`<dir>/<hash>/<command>.exe`). An installer that keeps its
    /// binary one level down is invisible to a lookup that only asks for
    /// `dir/command`.
    versioned_dirs: &'static [&'static str],
    /// Directories this agent keeps configuration/state in, relative to
    /// home. Presence is evidence the tool has been used on this machine.
    config_dirs: &'static [&'static str],
    /// `command` plus these arguments starts the tool in its own ACP mode.
    native_acp: Option<&'static [&'static str]>,
    /// The registry id of an ACP adapter that launches it over a package
    /// runner, when one exists.
    registry: Option<&'static str>,
    /// khor's own shim, when this vendor has one. Runs here, no npm.
    builtin: Option<&'static str>,
    /// khor can open an existing conversation of it in a terminal.
    resume: Option<&'static str>,
    /// khor can deliver a message into an existing conversation.
    send: Option<&'static str>,
    /// khor can enumerate its conversations.
    list: bool,
    /// khor can read its transcripts.
    read: bool,
}

/// `argv` shown to people (a placeholder in `<angle>` marks the input).
/// Directories whose **children** are version directories holding the
/// program (`<dir>/<hash>/codex.exe`).
///
/// A separate list from `program_dirs` because the depth is different: an
/// installer that keeps its binary one level down was invisible to a
/// lookup that only asked `dir/command`. That is not hypothetical — on
/// 2026-11-17 this machine had Codex installed at
/// `%LOCALAPPDATA%\OpenAI\Codex\bin\9e1da794...\codex.exe` and the roster
/// reported "not installed", so the new-session wizard fell back to naming
/// an agent that was not there at all.
#[cfg(windows)]
const CODEX_VERSIONED: &[&str] = &["AppData/Local/OpenAI/Codex/bin"];
#[cfg(not(windows))]
const CODEX_VERSIONED: &[&str] = &[];

const KNOWN: &[Known] = &[
    Known {
        id: "codex",
        name: "Codex",
        command: "codex",
        program_dirs: &[],
        versioned_dirs: CODEX_VERSIONED,
        config_dirs: &[".codex"],
        native_acp: None,
        registry: Some("codex-acp"),
        builtin: Some("_codexagent"),
        resume: Some("codex resume <id>"),
        send: Some("codex queue --thread <id> --message <text>"),
        list: true,
        read: true,
    },
    Known {
        id: "claude",
        name: "Claude Code",
        command: "claude",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".claude"],
        native_acp: None,
        registry: Some("claude-acp"),
        builtin: Some("_cagent"),
        resume: None,
        send: None,
        list: true,
        read: true,
    },
    Known {
        id: "dsh",
        name: "DeepSeek Harness",
        command: "dsh",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".dsh"],
        native_acp: Some(&["--profile", "acp"]),
        registry: None,
        builtin: None,
        resume: Some("dsh tui --resume <session>"),
        send: Some("dsh --profile headless --session-id <session> \"<text>\""),
        // Its stored conversations are listed from their header frames and
        // read frame by frame (`dsh_sessions`), and a subagent's label or a
        // provider title is the name — both implemented, so both claimed.
        // Round N had these `false` after the code existed; the driver's
        // own test compares the two answers now.
        list: true,
        read: true,
    },
    Known {
        id: "gemini",
        name: "Gemini CLI",
        command: "gemini",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".gemini"],
        native_acp: Some(&["--acp"]),
        registry: Some("gemini"),
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
    Known {
        id: "opencode",
        name: "OpenCode",
        command: "opencode",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".config/opencode", ".opencode"],
        native_acp: Some(&["acp"]),
        registry: None,
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
    Known {
        id: "qwen",
        name: "Qwen Code",
        command: "qwen",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".qwen"],
        native_acp: None,
        registry: Some("qwen-code"),
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
    Known {
        id: "copilot",
        name: "GitHub Copilot CLI",
        command: "copilot",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".copilot"],
        native_acp: Some(&["--acp"]),
        registry: Some("github-copilot-cli"),
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
    Known {
        id: "pi",
        name: "Pi",
        command: "pi",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".pi"],
        native_acp: None,
        registry: Some("pi-acp"),
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
    Known {
        id: "aider",
        name: "Aider",
        command: "aider",
        program_dirs: &[],
        versioned_dirs: &[],
        config_dirs: &[".aider"],
        native_acp: None,
        registry: None,
        builtin: None,
        resume: None,
        send: None,
        list: false,
        read: false,
    },
];

/// Where khor would start this agent, and how.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Launch {
    /// `builtin` | `native-acp` | `registry-acp` | `terminal`
    pub road: &'static str,
    /// The argv a person can read, placeholders in `<angle>`.
    pub said: String,
}

/// One row of the machine's own roster.
#[derive(Clone, Debug, Serialize)]
pub struct FleetRow {
    pub id: String,
    pub name: String,
    /// Absolute path of the program, when this machine has it.
    pub program: Option<String>,
    /// The configuration directory that exists, when one does. A machine
    /// can have the settings without the program (an uninstalled tool
    /// leaves them behind), which is why this is its own field.
    pub config: Option<String>,
    /// What khor would do with it, when it is installed.
    pub launch: Option<Launch>,
    /// `run`, `acp`, `list`, `read`, `resume`, `send`, `terminal`.
    pub capabilities: Vec<&'static str>,
    /// The registry id, so a face can look up the entry it came from.
    pub registry: Option<&'static str>,
}

/// The roster plus the one fact that decides how much of it works.
#[derive(Clone, Debug, Serialize)]
pub struct Fleet {
    /// `Some("npx")` / `Some("pnpm dlx")` when a package runner is here;
    /// `None` means every `registry-acp` road on this machine is closed
    /// and says so instead of failing at spawn time.
    pub runner: Option<&'static str>,
    pub agents: Vec<FleetRow>,
}

/// Finds the runner, then every agent, against this machine.
pub fn fleet() -> Fleet {
    let home = real_home();
    let path = crate::Node::user_path();
    let mut result = fleet_at(home.as_deref(), path);
    extend_detected(&mut result.agents, path);
    result
}

/// Where this machine's program for `id` is, by the roster's own rules.
///
/// **The launch path and the roster must agree about what "installed"
/// means.** Finding Codex in a versioned folder made the wizard offer
/// 「Codex · 对话」 while the agent's own spawn still resolved a bare
/// `codex` through `PATH` — a picker that shows it and a launcher that
/// cannot find it. [`crate::vendor_bin`] is the one resolution the spawns
/// use, and this is the roster's half of it.
pub fn program(id: &str) -> Option<String> {
    let home = real_home();
    let path = crate::Node::user_path();
    if let Some(known) = KNOWN.iter().find(|known| known.id == id) {
        return locate_program(known, home.as_deref(), path);
    }
    let (_, _, command, _) = EXTRA.iter().find(|(_, agent, _, _)| *agent == id)?;
    crate::find_program(command, path)
}

/// The Claude adapter delegates to Node's executable-only spawn API. A global
/// npm shim works in a terminal, but handing it to that API yields EINVAL.
/// Keep the selected installation and leave explicit user overrides alone.
pub(crate) fn adapter_program(id: &str) -> Option<String> {
    let found = program(id)?;
    #[cfg(windows)]
    if id == "claude" {
        return Some(claude_executable(found));
    }
    Some(found)
}

#[cfg(windows)]
fn claude_executable(found: String) -> String {
    let path = Path::new(&found);
    if path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("claude.cmd"))
        && let Some(dir) = path.parent()
    {
        let exe = dir
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("bin")
            .join("claude.exe");
        if exe.is_file() {
            return exe.display().to_string();
        }
    }
    found
}

/// [`fleet`] against a stated home and `PATH`, so it is testable without
/// this machine's own installations deciding the answer.
pub(crate) fn fleet_at(home: Option<&Path>, path: &str) -> Fleet {
    let runner = RUNNERS
        .iter()
        .find(|(program, _)| installed_program(program, home, path).is_some())
        .map(|(_, said)| *said);
    let agents: Vec<_> = KNOWN
        .iter()
        .map(|known| row_of(known, home, path, runner))
        .collect();
    Fleet { runner, agents }
}

/// Launch metadata only. Native ACP flags stay in the existing profiles;
/// registry adapters supply protocol semantics, never a per-agent GUI branch.
pub fn acp_spec(id: &str) -> Option<crate::AgentSpec> {
    acp_spec_at(id, real_home().as_deref(), crate::Node::user_path())
}
fn acp_spec_at(id: &str, home: Option<&Path>, path: &str) -> Option<crate::AgentSpec> {
    if let Some(known) = KNOWN
        .iter()
        .find(|known| known.id == id || known.registry == Some(id))
    {
        if known.builtin.is_some() {
            locate_program(known, home, path)?;
            return crate::agent_registry::builtin(known.registry?)?.spec();
        }
        if let Some(args) = known.native_acp {
            let command = locate_program(known, home, path)?;
            return Some(crate::AgentSpec {
                origin: None,
                command,
                args: args.iter().map(|s| s.to_string()).collect(),
            });
        }
        return registry_spec(known.registry?, home, path);
    }
    let (_, _, _, registry) = EXTRA.iter().find(|(_, agent, _, _)| *agent == id)?;
    registry_spec(registry.as_ref().copied()?, home, path)
}
fn registry_spec(id: &str, home: Option<&Path>, path: &str) -> Option<crate::AgentSpec> {
    let entry = crate::agent_registry::Known::find(id)?;
    installed_program(entry.argv?.first()?, home, path)?;
    entry.spec()
}

/// Resolve only the local launch copy: replicated/default specifications stay
/// byte-for-byte stable for catalog identity and native transcript readers.
pub(crate) fn local_launch_spec(spec: &crate::AgentSpec) -> crate::AgentSpec {
    local_launch_spec_at(spec, real_home().as_deref(), crate::Node::user_path())
}
fn local_launch_spec_at(
    spec: &crate::AgentSpec,
    home: Option<&Path>,
    path: &str,
) -> crate::AgentSpec {
    let mut local = spec.clone();
    if let Some(command) = installed_program(&spec.command, home, path) {
        local.command = command;
    }
    local
}

// A connector's storage identity need not be its executable or registry ID.
// These are command aliases, not parsers or guessed runtime capabilities.
const EXTRA: &[(&str, &str, &str, Option<&str>)] = &[
    ("amp", "amp", "amp", Some("amp")),
    ("antigravity", "antigravity", "agy", None),
    ("cline", "cline", "cline", Some("cline")),
    ("codebuff", "codebuff", "codebuff", None),
    ("cursor", "cursor", "cursor-agent", Some("cursor")),
    ("devin", "devin", "devin", Some("devin")),
    ("factory", "factory-droid", "droid", Some("factory-droid")),
    ("goose", "goose", "goose", Some("goose")),
    ("grok", "grok-build", "grok", Some("grok-build")),
    ("hermes", "hermes", "hermes", Some("hermes")),
    ("kimi", "kimi", "kimi", Some("kimi")),
    ("kiro", "kiro", "kiro-cli", Some("kiro")),
    ("omp", "omp", "omp", None),
    ("openclaw", "openclaw", "openclaw", None),
    ("openhands", "openhands", "openhands", None),
    ("prime_agent", "prime-agent", "prime", None),
    ("shelley", "shelley", "shelley", None),
    ("vibe", "vibe", "vibe", Some("mistral-vibe")),
];

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn extend_detected(rows: &mut Vec<FleetRow>, path: &str) {
    use franken_agent_detection::{AgentDetectOptions, detect_installed_agents};
    let Ok(report) = detect_installed_agents(&AgentDetectOptions {
        include_undetected: true,
        ..Default::default()
    }) else {
        return;
    };
    for entry in report.installed_agents {
        let canonical = match entry.slug.as_str() {
            "copilot_cli" => "copilot",
            "pi_agent" => "pi",
            s => s,
        };
        if let Some(row) = rows.iter_mut().find(|row| row.id == canonical) {
            if entry.detected {
                row.config = entry
                    .root_paths
                    .iter()
                    .find(|p| Path::new(p).is_dir())
                    .cloned();
            }
            continue;
        }
        let profile = EXTRA.iter().find(|(slug, _, _, _)| *slug == entry.slug);
        let (id, command, registry) = profile
            .map(|(_, id, command, registry)| (*id, Some(*command), *registry))
            .unwrap_or((entry.slug.as_str(), None, None));
        let program = command.and_then(|command| crate::find_program(command, path));
        if !entry.detected && program.is_none() {
            continue;
        }
        let spec = registry.and_then(|id| registry_spec(id, real_home().as_deref(), path));
        let launch = program.as_ref().map(|_| Launch {
            road: if spec.is_some() {
                "registry-acp"
            } else {
                "terminal"
            },
            said: registry
                .filter(|_| spec.is_some())
                .unwrap_or(command.unwrap_or(id))
                .into(),
        });
        let mut capabilities = Vec::new();
        if program.is_some() {
            capabilities.extend(["run", "terminal"]);
        }
        if spec.is_some() && program.is_some() {
            capabilities.extend(["acp", "needs-runner"]);
        }
        let name = registry
            .and_then(crate::agent_registry::Known::find)
            .map(|known| known.name)
            .unwrap_or(id);
        rows.push(FleetRow {
            id: id.into(),
            name: name.into(),
            program,
            config: entry
                .root_paths
                .iter()
                .find(|p| Path::new(p).is_dir())
                .cloned(),
            launch,
            capabilities,
            registry,
        });
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn extend_detected(_: &mut Vec<FleetRow>, _: &str) {}

fn row_of(
    known: &Known,
    home: Option<&Path>,
    path: &str,
    runner: Option<&'static str>,
) -> FleetRow {
    let program = locate_program(known, home, path);
    let config = locate_config(known, home);
    // Strongest claim first, the floor last: a reader scanning a row wants
    // to know khor can list and resume its conversations before being told
    // it can also be typed into a terminal.
    let mut capabilities: Vec<&'static str> = Vec::new();
    let mut launch = None;
    if program.is_some() {
        if let Some(args) = known.native_acp {
            launch = Some(Launch {
                road: "native-acp",
                said: format!("{} {}", known.command, join(args)),
            });
            capabilities.push("acp");
        } else if let Some(shim) = known.builtin {
            launch = Some(Launch {
                road: "builtin",
                said: format!("khor {shim}"),
            });
            capabilities.push("acp");
        } else if let Some(registry) = known.registry
            && runner.is_some()
        {
            launch = Some(Launch {
                road: "registry-acp",
                said: format!("{registry} ({})", runner.unwrap_or("")),
            });
            capabilities.push("acp");
        } else {
            launch = Some(Launch {
                road: "terminal",
                said: known.command.to_owned(),
            });
        }
        capabilities.push("run");
        // A builtin shim needs the vendor's own binary only; a registry
        // adapter needs a runner, and without one the row can still be
        // typed into a terminal.
        if launch.as_ref().is_some_and(|l| l.road == "registry-acp") {
            capabilities.push("needs-runner");
        }
        if known.list {
            capabilities.push("list");
        }
        if known.read {
            capabilities.push("read");
        }
        if known.resume.is_some() {
            capabilities.push("resume");
        }
        if known.send.is_some() {
            capabilities.push("send");
        }
    }
    // A desktop's shared store can be read even without a launchable CLI.
    if program.is_none() && config.is_some() {
        if known.list {
            capabilities.push("list");
        }
        if known.read {
            capabilities.push("read");
        }
    }
    capabilities.push("terminal");
    FleetRow {
        id: known.id.to_owned(),
        name: known.name.to_owned(),
        program,
        config,
        launch,
        capabilities,
        registry: known.registry,
    }
}

/// `home` plus a `/`-separated relative path, segment by segment.
///
/// The table spells directories with `/` on every platform, and
/// `Path::join("a/b")` would keep those slashes on Windows — producing a
/// path that a person never sees and that compares unequal to the real
/// one. Joining each segment gives the platform's own separators.
fn join_rel(home: &Path, rel: &str) -> std::path::PathBuf {
    let mut path = home.to_path_buf();
    for part in rel.split('/').filter(|part| !part.is_empty()) {
        path = path.join(part);
    }
    path
}

/// The documented per-user native/ npm installer directories supplement a
/// GUI process's older PATH. No shell profile or executable is run to detect
/// installation, and PATH entries retain precedence. The same lookup resolves
/// npx and the command later launched; detecting a shim must not advertise an
/// argv that still relies on the missing PATH entry.
fn installed_program(command: &str, home: Option<&Path>, path: &str) -> Option<String> {
    if let Some(found) = crate::find_program(command, path) {
        return Some(found);
    }
    #[cfg(windows)]
    if let Some(home) = home {
        for relative in [".local/bin", "AppData/Roaming/npm"] {
            let dir = join_rel(home, relative);
            if let Ok(extra) = std::env::join_paths([dir]) {
                if let Some(found) = crate::find_program(command, &extra.to_string_lossy()) {
                    return Some(found);
                }
            }
        }
    }
    #[cfg(not(windows))]
    let _ = home;
    None
}

fn locate_program(known: &Known, home: Option<&Path>, path: &str) -> Option<String> {
    if let Some(found) = installed_program(known.command, home, path) {
        return Some(found);
    }
    let home = home?;
    for dir in known.program_dirs {
        let base = join_rel(home, dir).join(known.command);
        // `find_program` gets the platform's own extensions from
        // `PATHEXT`; a hand-built path has to spell it out, and an
        // installer on Windows writes `aider.exe`, never `aider`.
        for candidate in [base.clone(), base.with_extension(exe_extension())] {
            if candidate.is_file() {
                return Some(candidate.display().to_string());
            }
        }
    }
    // **One version directory down.** Codex installs
    // `OpenAI/Codex/bin/<hash>/codex.exe`: the binary is not on `PATH`,
    // and it is not at a fixed path either — the folder name changes with
    // the build. Looking at the children is what makes "installed" true.
    for dir in known.versioned_dirs {
        let parent = join_rel(home, dir);
        let Ok(entries) = std::fs::read_dir(&parent) else {
            continue;
        };
        let mut candidates: Vec<std::path::PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path().join(known.command))
            .collect();
        // The newest build wins when an installer leaves several behind
        // (this machine had two). Sorting by name is enough: the names are
        // hashes of the build, and any of them starts the same CLI — the
        // point is to pick one deterministically rather than by readdir
        // order.
        candidates.sort_by(|a, b| b.cmp(a));
        for base in candidates {
            for candidate in [base.clone(), base.with_extension(exe_extension())] {
                if candidate.is_file() {
                    return Some(candidate.display().to_string());
                }
            }
        }
    }
    None
}

/// The suffix `std::env::consts::EXE_SUFFIX` without its leading dot, which
/// `Path::with_extension` wants.
fn exe_extension() -> &'static str {
    std::env::consts::EXE_SUFFIX.trim_start_matches('.')
}

fn locate_config(known: &Known, home: Option<&Path>) -> Option<String> {
    let home = home?;
    known
        .config_dirs
        .iter()
        .map(|dir| home.join(dir))
        .find(|candidate| candidate.is_dir())
        .map(|found| found.display().to_string())
}

fn join(args: &[&str]) -> String {
    args.join(" ")
}

/// The person's own home, not the store's: this roster is about the
/// machine, and a run with an isolated `KHOR_HOME` still sits on a machine
/// whose agents were installed by its owner.
fn real_home() -> Option<std::path::PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key).map(std::path::PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch home and `PATH` whose answer does not depend on what this
    /// machine happens to have installed.
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("khor-fleet-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
        fn dir(&self, rel: &str) -> std::path::PathBuf {
            // Built segment by segment: `join("bin/hashes/x")` keeps the
            // forward slashes on Windows, and then a path compared against
            // a real one differs only in its separators.
            let mut path = self.0.clone();
            for part in rel.split('/') {
                path = path.join(part);
            }
            std::fs::create_dir_all(&path).unwrap();
            path
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Whether the roster named this file, **however Windows spells it**.
    ///
    /// A Windows filesystem is case-insensitive and \`find_program\` answers
    /// with the name it built from \`PATHEXT\` (\`.EXE\`), which is the same
    /// file as the \`codex.exe\` the test wrote. Comparing the strings exactly
    /// made the merge with main fail on a path that names the right program
    /// (2026-11-19), which is the same lesson \`pathKey\` carries in the GUI.
    fn named_by(found: Option<&str>, want: &std::path::Path) -> bool {
        found.is_some_and(|p| p.eq_ignore_ascii_case(&want.display().to_string()))
    }

    /// A file `find_program` will call runnable.
    ///
    /// Windows only asks that it be a file; unix asks for the executable
    /// bit, and a test that wrote a plain file passed on Windows and would
    /// have failed in CI — the independent review caught it.
    fn write_program(path: &std::path::Path) {
        std::fs::write(path, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn detected_registry_alias_resolves_the_same_native_agent() {
        let scratch = Scratch::new("native-alias");
        let bin = scratch.dir("bin");
        let exe = bin.join(format!("copilot{}", std::env::consts::EXE_SUFFIX));
        write_program(&exe);
        let path = bin.display().to_string();
        let direct = acp_spec_at("copilot", Some(&scratch.0), &path).unwrap();
        let alias = acp_spec_at("github-copilot-cli", Some(&scratch.0), &path).unwrap();
        assert_eq!(direct, alias, "every catalog name must be queryable");
        assert!(named_by(Some(&alias.command), &exe));
        assert_eq!(alias.args, ["--acp"]);
    }

    #[test]
    fn a_desktop_store_is_readable_without_claiming_a_cli_launch() {
        let scratch = Scratch::new("desktop-store");
        for relative in [".codex", ".claude", ".dsh"] {
            scratch.dir(relative);
        }
        let fleet = fleet_at(
            Some(&scratch.0),
            &scratch.dir("empty-bin").display().to_string(),
        );
        for id in ["codex", "claude", "dsh"] {
            let row = fleet.agents.iter().find(|row| row.id == id).unwrap();
            assert!(row.program.is_none() && row.launch.is_none());
            assert!(
                row.config.is_some()
                    && row.capabilities.contains(&"read")
                    && row.capabilities.contains(&"list")
            );
            assert!(!row.capabilities.contains(&"run") && !row.capabilities.contains(&"acp"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn claude_adapter_uses_its_own_npm_engine_only_when_present() {
        let scratch = Scratch::new("claude-npm");
        let shim = scratch.0.join("claude.CMD").display().to_string();
        assert_eq!(claude_executable(shim.clone()), shim);
        let engine = scratch
            .dir("node_modules/@anthropic-ai/claude-code/bin")
            .join("claude.exe");
        write_program(&engine);
        assert!(named_by(Some(&claude_executable(shim)), &engine));
        let explicit = scratch.0.join("claude.exe").display().to_string();
        assert_eq!(claude_executable(explicit.clone()), explicit);
    }

    #[cfg(windows)]
    #[test]
    fn native_and_npm_installs_are_found_with_an_older_gui_path() {
        let scratch = Scratch::new("windows-installers");
        let path = scratch.dir("old-path").display().to_string();
        let native = scratch.dir(".local/bin");
        let npm = scratch.dir("AppData/Roaming/npm");
        let claude = native.join("claude.exe");
        write_program(&claude);
        for name in ["codex", "dsh", "npx"] {
            write_program(&npm.join(name));
            write_program(&npm.join(format!("{name}.cmd")));
            assert!(named_by(
                installed_program(name, Some(&scratch.0), &path).as_deref(),
                &npm.join(format!("{name}.cmd"))
            ));
        }
        let fleet = fleet_at(Some(&scratch.0), &path);
        assert_eq!(fleet.runner, Some("npx"));
        for id in ["claude", "codex", "dsh"] {
            let row = fleet.agents.iter().find(|row| row.id == id).unwrap();
            assert!(
                row.program.is_some(),
                "{id} is installed outside the GUI's PATH"
            );
            assert!(row.capabilities.contains(&"acp"));
        }
        let spec = crate::agent_registry::builtin("claude-acp")
            .unwrap()
            .spec()
            .unwrap();
        let before = spec.clone();
        let local = local_launch_spec_at(&spec, Some(&scratch.0), &path);
        assert!(named_by(Some(&local.command), &npm.join("npx.cmd")));
        assert_eq!(
            spec, before,
            "local resolution must not change catalog/native-reader identity"
        );
        assert_eq!(local.args, spec.args);
        let override_bin = scratch.dir("override");
        write_program(&override_bin.join("claude.exe"));
        assert!(
            named_by(
                installed_program(
                    "claude",
                    Some(&scratch.0),
                    &override_bin.display().to_string()
                )
                .as_deref(),
                &override_bin.join("claude.exe")
            ),
            "the supplied PATH keeps precedence"
        );
    }

    /// A `codex` on `PATH` and its home: the row must find both and offer
    /// khor's own shim rather than an npm adapter, because one exists.
    #[test]
    fn an_installed_agent_with_a_builtin_road_offers_it_without_a_runner() {
        let scratch = Scratch::new("builtin");
        let bin = scratch.dir("bin");
        let exe = bin.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
        write_program(&exe);
        scratch.dir(".codex");
        let fleet = fleet_at(Some(&scratch.0), &bin.display().to_string());
        let row = fleet.agents.iter().find(|r| r.id == "codex").unwrap();
        assert!(
            named_by(row.program.as_deref(), &exe),
            "the roster names the program it found: {:?}",
            row.program
        );
        assert!(row.config.is_some(), "the config home is its own fact");
        let launch = row.launch.as_ref().unwrap();
        assert_eq!(launch.road, "builtin");
        assert!(row.capabilities.contains(&"acp"));
        assert!(!row.capabilities.contains(&"needs-runner"));
        assert_eq!(fleet.runner, None, "nothing here needs a package runner");
    }

    /// With no program and no config, the row is present and says so: an
    /// agent khor knows about does not disappear from the roster.
    #[test]
    fn an_agent_that_is_not_installed_is_reported_rather_than_omitted() {
        let scratch = Scratch::new("absent");
        let bin = scratch.dir("bin");
        let fleet = fleet_at(Some(&scratch.0), &bin.display().to_string());
        let row = fleet.agents.iter().find(|r| r.id == "qwen").unwrap();
        assert_eq!(row.program, None);
        assert_eq!(row.config, None);
        assert_eq!(row.launch, None);
        assert_eq!(row.capabilities, vec!["terminal"]);
    }

    /// A tool whose own installer never puts its binary on `PATH` is still
    /// found where it lives — the directory list exists for exactly that.
    #[test]
    fn a_program_in_a_known_install_directory_is_found_off_the_path() {
        let scratch = Scratch::new("offpath");
        let bin = scratch.dir("bin");
        let elsewhere = scratch.dir("apps");
        let exe = elsewhere.join(format!("aider{}", std::env::consts::EXE_SUFFIX));
        write_program(&exe);
        // `aider` has no `program_dirs` in the shipped table, so this uses
        // a table-shaped lookup of its own rather than pretending the real
        // entry would find it.
        let known = Known {
            id: "aider",
            name: "Aider",
            command: "aider",
            program_dirs: &["apps"],
            versioned_dirs: &[],
            config_dirs: &[".aider"],
            native_acp: None,
            registry: None,
            builtin: None,
            resume: None,
            send: None,
            list: false,
            read: false,
        };
        let row = row_of(&known, Some(&scratch.0), &bin.display().to_string(), None);
        assert!(
            named_by(row.program.as_deref(), &exe),
            "the roster names the program it found: {:?}",
            row.program
        );
    }

    /// **One version directory down.**
    ///
    /// Codex installs `OpenAI/Codex/bin/<hash>/codex.exe`: not on `PATH`,
    /// and not at a fixed path — the folder name changes with the build.
    /// On 2026-11-17 this machine had it there and the roster said "not
    /// installed", so the new-session wizard fell back to naming Claude,
    /// which was not installed either. A lookup that only asks
    /// `dir/command` cannot see it.
    #[test]
    fn a_program_in_a_version_directory_is_found() {
        let scratch = Scratch::new("versioned");
        let bin = scratch.dir("bin");
        let newest = scratch.dir("bin/hashes/9e1da794");
        let older = scratch.dir("bin/hashes/0aaa0000");
        let suffix = std::env::consts::EXE_SUFFIX;
        let newest_exe = newest.join(format!("codex{suffix}"));
        let older_exe = older.join(format!("codex{suffix}"));
        write_program(&older_exe);
        write_program(&newest_exe);
        let known = Known {
            id: "codex",
            name: "Codex",
            command: "codex",
            program_dirs: &[],
            versioned_dirs: &["bin/hashes"],
            config_dirs: &[".codex"],
            native_acp: None,
            registry: None,
            builtin: None,
            resume: None,
            send: None,
            list: false,
            read: false,
        };
        let row = row_of(&known, Some(&scratch.0), &bin.display().to_string(), None);
        // Deterministic when several builds are left behind, and it is the
        // one whose directory sorts last — readdir order is not an answer.
        assert!(
            named_by(row.program.as_deref(), &newest_exe),
            "the roster names the program it found: {:?}",
            row.program
        );
    }

    /// A registry-only agent with a runner present is offered that road and
    /// says it needs one; with no runner the same row offers a terminal
    /// instead of a spawn that would fail.
    #[test]
    fn a_registry_adapter_needs_a_runner_and_falls_back_to_a_terminal_without_one() {
        let scratch = Scratch::new("registry");
        let bin = scratch.dir("bin");
        let exe = bin.join(format!("qwen{}", std::env::consts::EXE_SUFFIX));
        write_program(&exe);
        let npx = bin.join(format!("npx{}", std::env::consts::EXE_SUFFIX));
        write_program(&npx);
        let path = bin.display().to_string();

        let with_runner = fleet_at(Some(&scratch.0), &path);
        let row = with_runner.agents.iter().find(|r| r.id == "qwen").unwrap();
        assert_eq!(with_runner.runner, Some("npx"));
        assert_eq!(row.launch.as_ref().unwrap().road, "registry-acp");
        assert!(row.capabilities.contains(&"needs-runner"));

        // The same machine without the runner: the row stays, the road
        // changes, and nothing claims an adapter it cannot start.
        std::fs::remove_file(&npx).unwrap();
        let without = fleet_at(Some(&scratch.0), &path);
        let row = without.agents.iter().find(|r| r.id == "qwen").unwrap();
        assert_eq!(without.runner, None);
        assert_eq!(row.launch.as_ref().unwrap().road, "terminal");
        assert!(!row.capabilities.contains(&"acp"));
    }

    /// The shipped table is internally consistent: ids are unique, a road
    /// that promises a protocol has one, and every command shown to a
    /// person marks its input so it cannot be pasted as if it were whole.
    #[test]
    fn the_shipped_table_does_not_promise_what_it_cannot_deliver() {
        let mut seen = std::collections::BTreeSet::new();
        for known in KNOWN {
            assert!(seen.insert(known.id), "duplicate id {}", known.id);
            assert!(!known.name.is_empty(), "{} has no name", known.id);
            let has_road =
                known.builtin.is_some() || known.native_acp.is_some() || known.registry.is_some();
            if !has_road {
                // **A claim needs a way to deliver it**: either a road to
                // the agent, or khor's own reader for that vendor's store
                // (`agent_driver`). DSH has no road and still lists and
                // reads, because both are done here from the files it
                // writes — that is a different way to keep the promise, not
                // an absence of one.
                for (claimed, verb) in [(known.list, "list"), (known.read, "read")] {
                    if claimed {
                        assert!(
                            crate::agent_driver::has(known.id, verb),
                            "{} claims {verb} with no road and no reader",
                            known.id
                        );
                    }
                }
            }
            for shown in [known.resume, known.send].into_iter().flatten() {
                assert!(
                    shown.contains('<'),
                    "{} shows {shown:?} with no placeholder for the input",
                    known.id
                );
            }
        }
    }
}

/// Owned transport projection shared by local and remote installation pickers.
pub fn inventory() -> khor_core::session_import::AgentFleet {
    let fleet = fleet();
    khor_core::session_import::AgentFleet {
        runner: fleet.runner.map(str::to_owned),
        agents: fleet
            .agents
            .into_iter()
            .map(|row| {
                let (road, said) = row
                    .launch
                    .map(|launch| (Some(launch.road.to_owned()), Some(launch.said)))
                    .unwrap_or_default();
                khor_core::session_import::FleetAgent {
                    id: row.id,
                    name: row.name,
                    program: row.program,
                    config: row.config,
                    road,
                    said,
                    capabilities: row.capabilities.into_iter().map(str::to_owned).collect(),
                    registry: row.registry.map(str::to_owned),
                }
            })
            .collect(),
    }
}
