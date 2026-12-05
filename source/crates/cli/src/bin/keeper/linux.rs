use khor_catalog::{lang, msg};
use khor_runtime::{
    Image, Store,
    linux_keeper::{self, Launch},
    unix_supervisor::{ResidentChild, forward_stop_signals},
};
use khor_update::{CliInstallation, ServiceStartup};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Seek},
    os::{
        fd::AsRawFd,
        unix::fs::MetadataExt,
        unix::process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const CHILD_POLL: Duration = Duration::from_millis(200);
const WATCH_INTERVAL: Duration = Duration::from_secs(2);
const SWAP_GRACE: Duration = Duration::from_secs(10);
const STAGE_LIMIT: Duration = Duration::from_secs(30);

type Stamp = (u64, i64, i64, u64);

fn stamp(program: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(program).ok()?;
    Some((file.ino(), file.mtime(), file.mtime_nsec(), file.len()))
}

fn selected(watch: &Path) -> Option<(PathBuf, Stamp)> {
    let path = CliInstallation::active_program_for(watch).ok()?;
    if !CliInstallation::program_activation_ready(&path).ok()? {
        return None;
    }
    Some((path.clone(), stamp(&path)?))
}

fn timestamp() -> String {
    jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string()
}

fn prepare(launch: &Launch, preparer: &File, source: &Path) -> Result<Image, String> {
    let runtime = khor_runtime::local_directory().map_err(|error| error.to_string())?;
    let mut response = tempfile::tempfile_in(runtime).map_err(|error| error.to_string())?;
    let output = response.try_clone().map_err(|error| error.to_string())?;
    // Hold the verified preparer open, including if its pathname is swept.
    let mut worker = Command::new(format!("/proc/self/fd/{}", preparer.as_raw_fd()))
        .arg("_prepare_keeper")
        .arg(source)
        .stdin(Stdio::null())
        .stdout(output)
        .spawn()
        .map_err(|error| error.to_string())?;
    let began = Instant::now();
    loop {
        if let Some(status) = worker.try_wait().map_err(|error| error.to_string())? {
            if !status.success() {
                return Err(format!("runtime preparation failed: {status}"));
            }
            break;
        }
        if began.elapsed() >= STAGE_LIMIT {
            let _ = worker.kill();
            let _ = worker.wait();
            return Err("runtime preparation timed out".into());
        }
        sleep(Duration::from_millis(25));
    }
    if response
        .metadata()
        .map_err(|error| error.to_string())?
        .len()
        > 32 * 1024
    {
        return Err("runtime preparation returned an oversized path".into());
    }
    response.rewind().map_err(|error| error.to_string())?;
    let path: OsString = serde_json::from_reader(response).map_err(|error| error.to_string())?;
    let path = PathBuf::from(path);
    Store::local()
        .and_then(|store| store.open_cli_image(&path))
        .map_err(|error| error.to_string())?
        .filter(|image| launch.cli.contract().accepts(image.contract()))
        .ok_or_else(|| "prepared CLI has an incompatible runtime contract".into())
}

fn replace(launch: &Launch, image: &Image) -> io::Error {
    let mut command = Command::new(image.path());
    command
        .arg("serve")
        .env("KHOR_HOME", &launch.root)
        .env("KHOR_SHIELD_FROM", &launch.watched)
        .env("KHOR_RUNTIME_INSTALL_SOURCE", &launch.watched);
    if let Err(error) = image.lease().attach_host(&mut command) {
        return error;
    }
    command.exec()
}

fn rollback(
    launch: &Launch,
    preparer: &File,
    pending: Option<ServiceStartup>,
) -> Result<(), String> {
    if let Some(pending) = pending
        && pending.rollback()?
    {
        let source = CliInstallation::active_program_for(&launch.watched)?;
        let previous = prepare(launch, preparer, &source)?;
        return Err(replace(launch, &previous).to_string());
    }
    Ok(())
}

fn spawn(launch: &Launch, pending: Option<&ServiceStartup>) -> Result<ResidentChild, String> {
    let mut command = Command::new(launch.node.path());
    command
        .arg("serve")
        .env("KHOR_HOME", &launch.root)
        .env("KHOR_SERVE_KEPT", "1")
        .env("KHOR_RUNTIME_INSTALL_SOURCE", &launch.installed)
        .env("KHOR_STAGED_SESSION_HOST", launch.session.path());
    ServiceStartup::configure_child(pending, &mut command);
    launch
        .node
        .lease()
        .attach_host(&mut command)
        .map_err(msg::host_wont_start)?;
    let child = command.spawn().map_err(msg::host_wont_start)?;
    ResidentChild::track(child).map_err(msg::host_wont_start)
}

pub(super) fn run() -> Result<(), String> {
    if !std::env::args_os().skip(1).eq(["serve"]) {
        return Err("start the node with khor serve".into());
    }
    let launch = linux_keeper::receive().map_err(|error| error.to_string())?;
    lang::set(if launch.chinese {
        lang::Lang::Zh
    } else {
        lang::Lang::En
    });
    let preparer = File::open(launch.cli.path()).map_err(|error| error.to_string())?;
    forward_stop_signals().map_err(|error| error.to_string())?;
    let mut installed = stamp(&launch.installed);
    let mut refused = None;
    let mut backoff = 1u64;
    loop {
        let mut pending = ServiceStartup::for_image(&launch.watched, launch.cli.path())?;
        let mut child = match spawn(&launch, pending.as_ref()) {
            Ok(child) => child,
            Err(error) => {
                rollback(&launch, &preparer, pending)?;
                return Err(error);
            }
        };
        let born = Instant::now();
        let mut last_watch = born;
        let mut seen = None;
        let mut swap = None;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                break status;
            }
            if let Some(startup) = &pending {
                if startup.acknowledged(child.id()) {
                    match startup.confirm() {
                        Ok(()) => pending = None,
                        Err(error) => eprintln!("could not confirm CLI service startup: {error}"),
                    }
                } else if startup.expired(born) {
                    let _ = child.kill();
                }
            }
            child.enforce_stop_deadline();
            sleep(CHILD_POLL);
            if swap.is_some() || last_watch.elapsed() < WATCH_INTERVAL {
                continue;
            }
            last_watch = Instant::now();
            let Some((path, next_stamp)) = selected(&launch.watched) else {
                seen = None;
                continue;
            };
            if Some(next_stamp) == installed && launch.cli.path().is_file() {
                seen = None;
                continue;
            }
            if Some(next_stamp) == refused {
                continue;
            }
            if seen != Some(next_stamp) {
                seen = Some(next_stamp);
                continue;
            }
            let image = match prepare(&launch, &preparer, &path) {
                Ok(image) => image,
                Err(error) => {
                    eprintln!("{}", msg::serve_swap_refused(&timestamp(), error));
                    refused = Some(next_stamp);
                    continue;
                }
            };
            // Publication can take time. Only stop the live node for the
            // version still selected after preparation.
            if selected(&launch.watched) != Some((path, next_stamp)) {
                seen = None;
                continue;
            }
            if image.directory() == launch.cli.directory() {
                installed = Some(next_stamp);
                continue;
            }
            eprintln!(
                "{}",
                msg::serve_swapping(&timestamp(), launch.cli.version(), image.version())
            );
            swap = Some((next_stamp, image));
            child.request_stop(SWAP_GRACE);
        };
        if let Some((candidate_stamp, candidate)) = swap {
            drop(pending);
            let error = replace(&launch, &candidate);
            eprintln!("{}", msg::serve_keeper_stayed(&timestamp(), error));
            refused = Some(candidate_stamp);
            backoff = 1;
            continue;
        }
        rollback(&launch, &preparer, pending)?;
        if status.success() {
            return Ok(());
        }
        let reason = match (status.code(), status.signal()) {
            (Some(code), _) => msg::died_with_code(code),
            (None, Some(signal)) => msg::died_by_signal(signal),
            (None, None) => msg::died_unreadably().to_owned(),
        };
        if born.elapsed() >= Duration::from_secs(60) {
            backoff = 1;
        }
        eprintln!(
            "{}",
            msg::serve_died_restarting(&timestamp(), &reason, backoff)
        );
        sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(60);
    }
}
