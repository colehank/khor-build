//! A node's rollback images have their own catalog and reservation ownership.
use super::{
    HostImage, Role, Source, Store, build_release, host_at, inspect_supported,
    node_server::ServerImage,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResidentImages {
    cli: String,
    server: Option<String>,
    session_host: Option<String>,
}

impl ResidentImages {
    pub(crate) fn resident(&self) -> (&str, Role) {
        match self.server.as_deref() {
            Some(server) => (server, Role::NodeServer),
            None => (&self.cli, Role::Cli),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_cli(id: String) -> Self {
        Self {
            cli: id,
            server: None,
            session_host: None,
        }
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.cli.as_str())
            .chain(self.server.as_deref())
            .chain(self.session_host.as_deref())
    }
}

pub(crate) fn resident_store_path(root: &Path) -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStrExt;
    let root = std::fs::canonicalize(root).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    for word in root.as_os_str().encode_wide() {
        digest.update(word.to_le_bytes());
    }
    let local = Store::local().map_err(|error| error.to_string())?;
    Ok(local
        .directory()
        .join(".residents")
        .join(format!("{:x}", digest.finalize())))
}

pub(crate) fn resident_store(root: &Path) -> Result<Store, String> {
    let path = resident_store_path(root)?;
    let parent = path.parent().ok_or("resident catalog has no parent")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    khor_runtime::validate_local_directory(parent).map_err(|error| error.to_string())?;
    Store::open(path, khor_runtime::Limits::default()).map_err(|error| error.to_string())
}

/// Only a verified pre-split CLI can seed the first legacy handover. Keep
/// watching the installation after copying its retained executable image.
pub(crate) fn legacy_resident(source: &Path, watched: &Path) -> Result<HostImage, String> {
    if Store::image_for_program(source)
        .map_err(|error| error.to_string())?
        .is_none()
    {
        return Err("legacy fallback must be a leased private runtime image".into());
    }
    let mut cli = host_at(source)?;
    let selected = inspect_supported(cli.path())?.release;
    if selected.role != Role::Cli || selected.embedded.contains_key(super::SPLIT_LAYOUT) {
        return Err("legacy fallback is not a pre-split CLI".into());
    }
    cli.source = watched.to_owned();
    Ok(cli)
}

fn copy(image: &HostImage, store: &Store) -> Result<HostImage, String> {
    let selected = inspect_supported(image.path())?.release;
    if selected.role != image.image.role()
        || selected.version != image.image.version()
        || selected.contract != *image.image.contract()
        || selected.embedded != *image.image.embedded()
    {
        return Err("resident image differs from its verified runtime manifest".into());
    }
    let image_copy = store
        .stage_checked(
            selected.role,
            &selected.version,
            selected.contract.clone(),
            selected.embedded.clone(),
            Source::File(image.path()),
            |copy| {
                if inspect_supported(copy.path())
                    .map_err(io::Error::other)?
                    .release
                    != selected
                {
                    return Err(io::Error::other(
                        "resident image changed during rollback publication",
                    ));
                }
                Ok(())
            },
        )
        .map_err(|error| error.to_string())?;
    Ok(HostImage {
        image: image_copy,
        source: image.source.clone(),
    })
}

pub(crate) fn snapshot_resident(
    cli: &HostImage,
    server: Option<&ServerImage>,
    store: &Store,
) -> Result<(HostImage, Option<ServerImage>, ResidentImages), String> {
    let cli = copy(cli, store)?;
    let server = server
        .map(|server| -> Result<_, String> {
            Ok(ServerImage {
                server: copy(&server.server, store)?,
                session_host: server
                    .session_host
                    .as_ref()
                    .map(|host| copy(host, store))
                    .transpose()?,
            })
        })
        .transpose()?;
    let images = ResidentImages {
        cli: cli.image.id().map_err(|error| error.to_string())?,
        server: server
            .as_ref()
            .map(|server| server.server.image.id())
            .transpose()
            .map_err(|error| error.to_string())?,
        session_host: server
            .as_ref()
            .and_then(|server| server.session_host.as_ref())
            .map(|host| host.image.id())
            .transpose()
            .map_err(|error| error.to_string())?,
    };
    Ok((cli, server, images))
}

pub(crate) fn restore_resident(
    store: &Store,
    images: &ResidentImages,
    source: &Path,
) -> Result<(HostImage, Option<ServerImage>), String> {
    let hold = |id: &str| -> Result<HostImage, String> {
        Ok(HostImage {
            image: store.hold(id).map_err(|error| error.to_string())?,
            source: source.into(),
        })
    };
    let cli = hold(&images.cli)?;
    let selected = inspect_supported(cli.path())?.release;
    if cli.image.role() != Role::Cli
        || !build_release(Role::Cli)
            .contract
            .accepts(cli.image.contract())
        || selected.role != Role::Cli
        || selected.version != cli.image.version()
        || selected.contract != *cli.image.contract()
        || selected.embedded != *cli.image.embedded()
    {
        return Err("saved resident CLI has an incompatible runtime contract".into());
    }
    let Some(server_id) = images.server.as_deref() else {
        if images.session_host.is_some() || selected.embedded.contains_key(super::SPLIT_LAYOUT) {
            return Err("saved inline resident unexpectedly selects a split session host".into());
        }
        return Ok((cli, None));
    };
    if selected.portable && images.session_host.is_none() {
        return Err("saved portable resident has no session host".into());
    }
    let server = hold(server_id)?;
    if server.image.role() != Role::NodeServer
        || server.image.version() != cli.image.version()
        || server.image.contract() != cli.image.contract()
        || server.image.embedded() != cli.image.embedded()
    {
        return Err("saved resident CLI and node runtime disagree".into());
    }
    let cli_build = crate::updates::inspect(cli.path())?;
    let node_build = crate::updates::inspect(server.path())?;
    if cli_build.build != node_build.build || cli_build.platform != node_build.platform {
        return Err("saved node belongs to a different build than its CLI".into());
    }
    let session_host = images
        .session_host
        .as_deref()
        .map(|id| -> Result<_, String> {
            let host = hold(id)?;
            if host.image.role() != Role::SessionHost
                || host.image.version() != cli.image.version()
                || !cli.image.contract().accepts(host.image.contract())
            {
                return Err("saved session host differs from its resident runtime".into());
            }
            Ok(host)
        })
        .transpose()?;
    Ok((
        cli,
        Some(ServerImage {
            server,
            session_host,
        }),
    ))
}
