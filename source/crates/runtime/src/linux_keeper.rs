//! Handoff from the CLI to the node-local Linux supervisor.
use crate::{Image, Role, Store, lease};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Seek},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
};

const PLAN_FD: &str = "KHOR_KEEPER_PLAN_FD";
const CLI_LEASE: &str = "KHOR_KEEPER_CLI_LEASE";
const NODE_LEASE: &str = "KHOR_KEEPER_NODE_LEASE";
const SESSION_LEASE: &str = "KHOR_KEEPER_SESSION_LEASE";
// OS strings can occupy four JSON bytes per path byte. Keep this bounded
// without making non-UTF-8 paths smaller than the OS permits.
const MAX_PLAN_BYTES: u64 = 128 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    root: OsString,
    watched: OsString,
    installed: OsString,
    cli: OsString,
    node: OsString,
    session: OsString,
    chinese: bool,
}

/// Preserve the published image leases until the supervisor has taken its own.
pub fn configure(
    command: &mut Command,
    root: &Path,
    watched: &Path,
    installed: &Path,
    images: [&Image; 3],
    chinese: bool,
) -> io::Result<()> {
    let [cli, node, session] = images;
    let plan = Plan {
        root: root.canonicalize()?.into_os_string(),
        watched: watched.as_os_str().to_owned(),
        installed: installed.as_os_str().to_owned(),
        cli: cli.path().as_os_str().to_owned(),
        node: node.path().as_os_str().to_owned(),
        session: session.path().as_os_str().to_owned(),
        chinese,
    };
    let bytes = serde_json::to_vec(&plan)?;
    if bytes.len() as u64 > MAX_PLAN_BYTES {
        return Err(io::Error::other("keeper launch plan is too large"));
    }
    use std::io::Write;
    let mut file = tempfile::tempfile_in(crate::local_directory()?)?;
    file.write_all(&bytes)?;
    file.rewind()?;
    lease::inherit_file(command, PLAN_FD, file)?;
    cli.lease().attach_as(command, CLI_LEASE)?;
    node.lease().attach_as(command, NODE_LEASE)?;
    session.lease().attach_as(command, SESSION_LEASE)?;
    command.arg("serve").env("KHOR_HOME", plan.root);
    Ok(())
}

pub struct Launch {
    pub root: PathBuf,
    pub watched: PathBuf,
    pub installed: PathBuf,
    pub cli: Image,
    pub node: Image,
    pub session: Image,
    pub chinese: bool,
}

fn image(path: &Path, store: Store, role: Role, inherited: &str) -> io::Result<Image> {
    if path.parent().and_then(Path::parent) != Some(store.directory()) {
        return Err(io::Error::other(
            "keeper component is outside its runtime catalog",
        ));
    }
    let image = Store::image_for_program(path)?
        .filter(|entry| entry.role() == role)
        .ok_or_else(|| {
            io::Error::other("keeper component is not a managed image of the expected role")
        })?;
    image.lease().verify_inherited(inherited)?;
    Ok(image)
}

pub fn receive() -> io::Result<Launch> {
    let keeper = crate::current_image()?
        .filter(|image| image.role() == Role::Keeper)
        .ok_or_else(|| io::Error::other("keeper is not a managed image"))?;
    let fd = lease::inherited_fd(PLAN_FD)?;
    let file = File::open(format!("/proc/self/fd/{fd}"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 0 || metadata.len() > MAX_PLAN_BYTES {
        return Err(io::Error::other("invalid keeper launch descriptor"));
    }
    let plan: Plan = serde_json::from_reader(file.take(MAX_PLAN_BYTES + 1))?;
    let root = PathBuf::from(plan.root);
    let watched = PathBuf::from(plan.watched);
    let installed = PathBuf::from(plan.installed);
    if !root.is_absolute() || !watched.is_absolute() || !installed.is_absolute() {
        return Err(io::Error::other("keeper launch paths must be absolute"));
    }
    if std::fs::read_to_string(root.join(".khor/serve.pid"))?.trim()
        != std::process::id().to_string()
    {
        return Err(io::Error::other(
            "keeper does not own the serve registration",
        ));
    }
    let cli = Store::local()?
        .open_cli_image(Path::new(&plan.cli))?
        .ok_or_else(|| io::Error::other("keeper CLI is outside its local catalogs"))?;
    cli.lease().verify_inherited(CLI_LEASE)?;
    let node = image(
        Path::new(&plan.node),
        Store::node_servers()?,
        Role::NodeServer,
        NODE_LEASE,
    )?;
    let session = image(
        Path::new(&plan.session),
        Store::session_hosts()?,
        Role::SessionHost,
        SESSION_LEASE,
    )?;
    for component in [keeper, &node, &session] {
        if component.version() != node.version() || !cli.contract().accepts(component.contract()) {
            return Err(io::Error::other(
                "keeper launch components do not match the CLI generation",
            ));
        }
    }
    if keeper.embedded() != node.embedded() {
        return Err(io::Error::other(
            "keeper and node have different embedded-resource metadata",
        ));
    }
    Ok(Launch {
        root,
        watched,
        installed,
        cli,
        node,
        session,
        chinese: plan.chinese,
    })
}
