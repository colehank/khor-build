//! Durable console work shared by the resident, native and compatibility faces.
use khor_catalog::msg;
use khor_node::console_receipts::{
    Stored, checkpoint_on, lock, now, path, process_started, publish_on, read, safe_id, save,
};
use khor_node::{
    CommandRecord, Node,
    console_submit::{Request, Submission, Workdir},
};
use std::{fs, path::Path, sync::Arc};

pub fn install(node: &Node) {
    node.install_console_executor(serve);
}

pub fn validate(line: &str, token: &str) -> Result<Vec<String>, String> {
    if !(16..=64).contains(&token.len()) || !safe_id(token) {
        return Err(msg::console_token_invalid().to_owned());
    }
    let argv = crate::parse_line(line)?;
    let word = argv.first().ok_or_else(|| msg::console_unknown(""))?;
    if !crate::catalog()
        .iter()
        .any(|c| c.word == *word || c.aliases.contains(word))
    {
        return Err(msg::console_unknown(word));
    }
    Ok(argv)
}
struct Claim {
    stored: Stored,
    fresh: bool,
    guard: fs::File,
}
fn prepare(
    node: &Node,
    line: &str,
    token: &str,
    input: Option<&str>,
    board: &str,
    argv: &[String],
    managed: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Claim, String> {
    if cancelled() {
        return Err(msg::console_interrupted().into());
    }
    let root = node.root();
    let word = argv.first().expect("validated console command");
    if board != khor_node::wide::BROADCAST {
        node.khor_conversation(board)?;
    }
    let origin = khor_node::console_receipts::origin(root, node.device_str())?;
    let prefix = if board == khor_node::wide::BROADCAST {
        origin[..16].to_owned()
    } else {
        blake3::hash(board.as_bytes()).to_hex()[..16].to_owned()
    };
    let id = format!("cmd-{prefix}-{token}");
    let fingerprint = blake3::hash(&serde_json::to_vec(&(line, input)).map_err(|e| e.to_string())?)
        .to_hex()
        .to_string();
    let _submission_lock = lock(root, &id)?;
    if cancelled() {
        return Err(msg::console_interrupted().into());
    }
    if path(root, &id).try_exists().map_err(|e| e.to_string())? {
        let prior = read(root, &id)?;
        if prior.fingerprint != fingerprint {
            return Err(msg::console_token_conflict().to_owned());
        }
        publish_on(&node, &prior)?;
        return Ok(Claim {
            stored: prior,
            fresh: false,
            guard: _submission_lock,
        });
    }
    let private = input.is_some() || crate::private_invocation(&argv);
    let record = CommandRecord {
        id: id.clone(),
        line: if private {
            format!("/{word} …")
        } else {
            line.to_owned()
        },
        owner: node.device_str().to_owned(),
        owner_name: node.shown_name().to_owned(),
        status: "running".to_owned(),
        started_at_ms: now(),
        ended_at_ms: None,
        stdout: String::new(),
        stderr: String::new(),
        data_json: None,
        session: None,
        error: None,
        agent: None,
    };
    let mut stored = Stored {
        board: board.into(),
        fingerprint,
        pid: std::process::id(),
        process_started: process_started(),
        private,
        record,
        origin: managed.then_some(origin),
    };
    save(root, &stored)?;
    if let Err(e) = publish_on(&node, &stored) {
        stored.record.status = "interrupted".to_owned();
        stored.record.ended_at_ms = Some(now());
        stored.record.error = Some(e.clone());
        save(root, &stored)?;
        return Err(e);
    }
    // A failed read receipt must not leave a claimed command unstarted.
    let _ = node.seen_snapshot(
        &khor_node::SessionId(khor_node::wide::BROADCAST.to_owned()),
        &[khor_node::SeenMessage {
            id: id.clone(),
            at_ms: stored.record.started_at_ms,
        }],
    );
    Ok(Claim {
        stored,
        fresh: true,
        guard: _submission_lock,
    })
}

pub fn run(root: &Path, line: &str, token: &str, input: Option<&str>) -> Result<String, String> {
    run_in(root, line, token, input, khor_node::wide::BROADCAST)
}
pub fn run_in(
    root: &Path,
    line: &str,
    token: &str,
    input: Option<&str>,
    board: &str,
) -> Result<String, String> {
    run_in_with_node(root, None, line, token, input, board)
}
pub fn run_in_with_node(
    root: &Path,
    in_process: Option<&Arc<Node>>,
    line: &str,
    token: &str,
    input: Option<&str>,
    board: &str,
) -> Result<String, String> {
    let argv = validate(line, token)?;
    let supplied = in_process.is_some();
    let node = match in_process {
        Some(node) => {
            node.require_serving()?;
            node.clone()
        }
        None => Arc::new(Node::open(root.to_path_buf())?),
    };
    let Claim {
        stored,
        fresh,
        guard,
    } = prepare(&node, line, token, input, board, &argv, false, || false)?;
    let id = stored.record.id.clone();
    if !fresh {
        return Ok(id);
    }
    let recovery = stored.clone();
    let execution_node = node.clone();
    let input = input.map(str::to_owned);
    let spawned = std::thread::Builder::new()
        .name("khor-command".to_owned())
        .spawn(move || execute(execution_node, stored, argv, input, supplied, None));
    if let Err(e) = spawned {
        let mut failed = recovery;
        failed.record.status = "failed".into();
        failed.record.error = Some(e.to_string());
        failed.record.ended_at_ms = Some(now());
        save(node.root(), &failed)?;
        publish_on(&node, &failed)?;
        return Err(e.to_string());
    }
    drop(guard);
    Ok(id)
}

fn serve(node: Arc<Node>, request: Request, submission: &mut Submission) -> Result<(), String> {
    request.validate()?;
    let argv = validate(&request.line, &request.token)?;
    node.require_serving()?;
    let Claim {
        stored,
        fresh,
        guard,
    } = prepare(
        &node,
        &request.line,
        &request.token,
        request.input.as_deref(),
        &request.board,
        &argv,
        true,
        || submission.cancelled_before_claim(),
    )?;
    submission.respond(Ok(stored.record.id.clone()));
    drop(guard);
    if fresh {
        if let [word, flag, typed] = argv.as_slice()
            && word == "id"
            && flag == "--reset"
        {
            let recovery = stored.clone();
            let accepted = node.reset_identity_with_completion(typed, move |completion| {
                let mut stored = stored;
                finish_record(&mut stored, Ok(identity_outcome(completion.result)));
                let _lock = lock(completion.node.root(), &stored.record.id)?;
                save(completion.node.root(), &stored)?;
                // Preserve the final local answer even when this generation
                // has since stopped; the original read path can publish it.
                if completion.node.require_serving().is_ok() {
                    let _ = publish_on(&completion.node, &stored);
                }
                Ok(())
            });
            if let Err(why) = accepted {
                let mut failed = recovery;
                finish_record(&mut failed, Ok(identity_outcome(Err(why))));
                let _ = checkpoint_on(&node, &failed);
            }
            // The original console worker now releases its Call. The control
            // packet, not a waiting command, owns reset and its final receipt.
            return Ok(());
        }
        execute(
            node,
            stored,
            argv,
            request.input,
            true,
            Some(request.workdir),
        );
    }
    Ok(())
}

fn execute(
    node: Arc<Node>,
    mut stored: Stored,
    argv: Vec<String>,
    input: Option<String>,
    supplied: bool,
    workdir: Option<Workdir>,
) {
    let root = node.root().to_owned();
    let progress = std::sync::Arc::new(std::sync::Mutex::new((
        stored.clone(),
        std::time::Instant::now(),
    )));
    let progress_node = node.clone();
    let sink: crate::ProgressSink = std::sync::Arc::new(move |event| {
        let Ok(mut progress) = progress.lock() else {
            return;
        };
        let stream = if event.stream == "stderr" {
            &mut progress.0.record.stderr
        } else {
            &mut progress.0.record.stdout
        };
        stream.push_str(&event.text);
        *stream = bounded(std::mem::take(stream));
        if progress.1.elapsed() >= std::time::Duration::from_millis(500) {
            let _ = checkpoint_on(&progress_node, &progress.0);
            progress.1 = std::time::Instant::now();
        }
    });
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if supplied {
            match workdir {
                Some(workdir) => crate::execution::execute_with_at(
                    node.clone(),
                    &argv,
                    input.as_deref(),
                    Some(sink),
                    workdir,
                ),
                None => crate::execute_with_on(node.clone(), &argv, input.as_deref(), Some(sink)),
            }
        } else {
            crate::execute_with(&root, &argv, input.as_deref(), Some(sink))
        }
    }));
    finish_record(&mut stored, answer);
    // Keep the completed answer first. A publish failure can be
    // healed by a later read without executing anything again.
    let _ = checkpoint_on(&node, &stored);
}

fn identity_outcome(result: Result<(), String>) -> crate::CommandOutcome {
    match result {
        Ok(()) => crate::CommandOutcome {
            stdout: format!("{}\n", khor_catalog::cli::identity_reset()),
            ..Default::default()
        },
        Err(why) => crate::CommandOutcome {
            exit_code: 1,
            error: Some(why),
            ..Default::default()
        },
    }
}

fn finish_record(stored: &mut Stored, answer: std::thread::Result<crate::CommandOutcome>) {
    match answer {
        Ok(out) => {
            stored.record.status = if out.exit_code == 0 { "done" } else { "failed" }.to_owned();
            stored.record.stdout = bounded(out.stdout);
            stored.record.stderr = bounded(out.stderr);
            stored.record.data_json = out
                .data
                .and_then(|v| serde_json::to_string(&v).ok())
                .filter(|s| s.len() <= OUTPUT_MAX);
            stored.record.session = out.session;
            stored.record.error = out.error;
        }
        Err(_) => {
            stored.record.status = "interrupted".to_owned();
            stored.record.error = Some(msg::console_interrupted().to_owned());
        }
    }
    stored.record.ended_at_ms = Some(now().max(stored.record.started_at_ms + 1));
}

#[doc(hidden)]
pub const OUTPUT_MAX: usize = 128 * 1024;
#[doc(hidden)]
pub fn bounded(mut value: String) -> String {
    if value.len() > OUTPUT_MAX {
        let mut end = OUTPUT_MAX;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        value.truncate(end);
        value.push('\n');
        value.push_str(msg::console_output_cut());
    }
    value
}
