use super::{
    EmbeddedAsset, HostImage, Image, Release, Role, Source, Store, inspect, session_host_image,
};
use std::{
    io,
    path::Path,
    process::{Child, Command},
    sync::OnceLock,
};

static EMBEDDED: OnceLock<EmbeddedAsset> = OnceLock::new();
static EMBEDDED_IMAGE: OnceLock<String> = OnceLock::new();

/// A standalone CLI carries its resident and session host in one artifact.
pub fn register_embedded(bytes: &'static [u8], published: fn()) {
    let _ = EMBEDDED.set(EmbeddedAsset { bytes, published });
}

pub(crate) struct ServerImage {
    pub(super) server: HostImage,
    // The keeper holds this lease until its resident has exited.
    pub(super) session_host: Option<HostImage>,
}

impl ServerImage {
    pub(crate) fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        command.env_remove(session_host_image::STAGED_HOST);
        if let Some(host) = &self.session_host {
            command.env(session_host_image::STAGED_HOST, host.path());
        }
        self.server.spawn(command)
    }
}

pub(crate) fn resident_command(
    cli: &HostImage,
    server: Option<&ServerImage>,
    root: &Path,
) -> Command {
    let mut command = if let Some(server) = server {
        let mut command = Command::new(server.server.path());
        command.arg("serve");
        command
    } else {
        let mut command = Command::new(cli.path());
        command.args(std::env::args_os().skip(1));
        command
    };
    command.env("KHOR_HOME", root);
    command
}

/// Selects the resident that belongs to the watched CLI generation.
pub(crate) fn for_cli(cli: &HostImage) -> Result<Option<ServerImage>, String> {
    let installed = std::fs::canonicalize(&cli.source).map_err(|error| error.to_string())?;
    let candidate = installed.with_file_name(Role::NodeServer.executable());
    let embedded = EMBEDDED.get().copied();
    #[cfg(windows)]
    let embedded = if embedded.is_some()
        && crate::updates::inspect(cli.path())?.build != crate::updates::program_info()?.build
    {
        // The running keeper's payload cannot describe another CLI build.
        None
    } else {
        embedded
    };
    let source = if let Some(asset) = embedded {
        Source::Bytes(asset.bytes)
    } else if candidate.try_exists().map_err(|error| error.to_string())? {
        Source::File(&candidate)
    } else {
        #[cfg(windows)]
        {
            let selected = inspect(cli.path())?.release;
            if !selected.embedded.contains_key(super::SPLIT_LAYOUT) {
                // The pre-split CLI is its own node. Its authenticated
                // manifest and immutable image still receive the normal checks.
                return Ok(None);
            }
            return Err("khor-server is missing from this Khor installation".into());
        }
        #[cfg(not(windows))]
        {
            // Source-built CLIs without a staged product can still run their development fixture.
            if crate::updates::program_info()?.build.release.is_some() {
                return Err("khor-server is missing from this Khor installation".into());
            }
            return Ok(None);
        }
    };
    // The keeper can outlive the selected CLI generation. Its compiled-in
    // resources describe the keeper, not the executable it is selecting.
    let expected = inspect(cli.path())?.release;
    if expected.contract != *cli.image.contract() {
        return Err("selected CLI runtime contract differs from its image".into());
    }
    let image = publish(&expected, source)?;
    let cli_build = crate::updates::inspect(cli.path())?;
    let node_build = crate::updates::inspect(image.path())?;
    if cli_build.build != node_build.build || cli_build.platform != node_build.platform {
        return Err("khor-server belongs to a different build than the selected CLI".into());
    }
    let session_host = if embedded.is_some() {
        Some(session_host_image::stage_embedded_for_server(
            installed.clone(),
        )?)
    } else {
        let candidate = installed.with_file_name(Role::SessionHost.executable());
        if candidate.try_exists().map_err(|error| error.to_string())? {
            Some(session_host_image::stage_file_for_server(
                &candidate,
                installed.clone(),
                &expected,
            )?)
        } else if expected.portable {
            return Err("khor-session-host is missing from this Khor installation".into());
        } else {
            None
        }
    };
    let server = HostImage {
        image,
        source: installed,
    };
    Ok(Some(ServerImage {
        server,
        session_host,
    }))
}

fn validate(expected: &Release, actual: &Release) -> io::Result<()> {
    if actual.role != Role::NodeServer
        || actual.platform != expected.platform
        || actual.version != expected.version
        || actual.contract != expected.contract
        || actual.embedded != expected.embedded
    {
        return Err(io::Error::other(
            "khor-server does not match the selected CLI runtime contract",
        ));
    }
    Ok(())
}

fn publish(expected: &Release, source: Source<'_>) -> Result<Image, String> {
    let store = Store::node_servers().map_err(|error| error.to_string())?;
    let stage = || {
        if let Source::File(path) = source {
            let installed = inspect(path)?.release;
            validate(expected, &installed).map_err(|error| error.to_string())?;
        }
        store
            .publish_checked(
                Role::NodeServer,
                &expected.version,
                expected.contract.clone(),
                expected.embedded.clone(),
                source,
                |image| {
                    validate(
                        expected,
                        &inspect(image.path()).map_err(io::Error::other)?.release,
                    )
                },
            )
            .map_err(|error| error.to_string())
    };
    if let Source::File(path) = source {
        let cache = khor_runtime::SourceCache::at(store.directory().join("sources.json"));
        if let Ok(Some(image)) = cache.lookup_with(path, |id| store.hold(id))
            && compatible(expected, &image)
        {
            return Ok(image);
        }
        return cache.remember_publication(path, stage);
    }
    if let Some(id) = EMBEDDED_IMAGE.get()
        && let Ok(image) = store.hold(id)
        && compatible(expected, &image)
    {
        return Ok(image);
    }
    let image = stage()?;
    if let Some(asset) = EMBEDDED.get() {
        (asset.published)();
    }
    if let Ok(id) = image.id() {
        let _ = EMBEDDED_IMAGE.set(id);
    }
    Ok(image)
}

fn compatible(cli: &Release, node: &Image) -> bool {
    node.role() == Role::NodeServer
        && node.version() == cli.version
        && node.contract() == &cli.contract
        && node.embedded() == &cli.embedded
}
