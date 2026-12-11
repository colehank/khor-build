//! Session workers use a dedicated executable and catalog. Development harnesses can still self-exec.
use super::{
    EmbeddedAsset, HostImage, Role, Source, Store, current, inspect, prepare_entry,
    report_runtime_info,
};
use std::{io, path::Path, sync::OnceLock};

pub(super) const STAGED_HOST: &str = "KHOR_STAGED_SESSION_HOST";

static EMBEDDED: OnceLock<EmbeddedAsset> = OnceLock::new();
static EMBEDDED_IMAGE: OnceLock<String> = OnceLock::new();

/// A standalone CLI carries the sidecar in its single distribution artifact.
pub fn register_embedded(bytes: &'static [u8], published: fn()) {
    let _ = EMBEDDED.set(EmbeddedAsset { bytes, published });
}

pub(crate) fn enter() -> Result<(), String> {
    prepare_entry();
    report_runtime_info();
    khor_runtime::enter_current().map_err(|error| format!("cannot enter session runtime: {error}"))
}

pub(crate) fn select(
    legacy: impl FnOnce() -> Result<HostImage, String>,
) -> Result<HostImage, String> {
    let running = crate::self_exe()?;
    let installed = crate::installed_exe()?;
    if running
        .file_name()
        .is_some_and(|name| name == Role::SessionHost.executable())
    {
        let image = Store::image_for_program(&running)
            .map_err(|error| error.to_string())?
            .ok_or("running session host has no runtime lease")?;
        return Ok(HostImage {
            image,
            source: installed,
        });
    }

    if let Some(asset) = EMBEDDED.get() {
        return select_embedded(asset, installed);
    }

    if running
        .file_name()
        .is_some_and(|name| name == Role::NodeServer.executable())
        && let Some(path) = std::env::var_os(STAGED_HOST)
    {
        return select_staged(Path::new(&path), installed);
    }

    let name = Role::SessionHost.executable();
    for candidate in [running.with_file_name(name), installed.with_file_name(name)] {
        if candidate.try_exists().map_err(|error| error.to_string())? {
            return select_file(&candidate, installed);
        }
    }

    if khor_update::build_identity()?.release.is_some() {
        return Err("khor-session-host is missing from this Khor installation".into());
    }
    legacy()
}

fn select_file(path: &Path, installed: std::path::PathBuf) -> Result<HostImage, String> {
    let expected = current()?.release;
    select_file_for(path, installed, &expected, false)
}

pub(super) fn stage_file_for_server(
    path: &Path,
    installed: std::path::PathBuf,
    expected: &super::Release,
) -> Result<HostImage, String> {
    select_file_for(path, installed, expected, true)
}

fn select_file_for(
    path: &Path,
    installed: std::path::PathBuf,
    expected: &super::Release,
    exact_version: bool,
) -> Result<HostImage, String> {
    let store = Store::session_hosts().map_err(|error| error.to_string())?;
    let cache = khor_runtime::SourceCache::at(store.directory().join("sources.json"));
    if let Ok(Some(image)) = cache.lookup_with(path, |id| store.hold(id))
        && image.role() == Role::SessionHost
        && expected.contract.accepts(image.contract())
        && (!exact_version || image.version() == expected.version)
    {
        return Ok(HostImage {
            image,
            source: installed,
        });
    }

    let image = cache.remember_publication(path, || {
        let selected = inspect(path)?.release;
        if selected.role != Role::SessionHost
            || selected.platform != expected.platform
            || !expected.contract.accepts(&selected.contract)
            || (exact_version && selected.version != expected.version)
        {
            return Err("khor-session-host does not match this Khor runtime contract".into());
        }
        store
            .publish_checked(
                Role::SessionHost,
                &selected.version,
                selected.contract.clone(),
                selected.embedded.clone(),
                Source::File(path),
                |image| {
                    if inspect(image.path()).map_err(io::Error::other)?.release != selected {
                        return Err(io::Error::other(
                            "khor-session-host changed during runtime publication",
                        ));
                    }
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())
    })?;
    Ok(HostImage {
        image,
        source: installed,
    })
}

pub(super) fn stage_embedded_for_server(
    installed: std::path::PathBuf,
) -> Result<HostImage, String> {
    let asset = EMBEDDED
        .get()
        .ok_or("standalone Khor is missing its embedded session host")?;
    select_embedded(asset, installed)
}

fn select_staged(path: &Path, installed: std::path::PathBuf) -> Result<HostImage, String> {
    let store = Store::session_hosts().map_err(|error| error.to_string())?;
    let catalog = path.parent().and_then(Path::parent);
    #[allow(unused_mut)]
    let mut owned_catalog = catalog == Some(store.directory());
    #[cfg(windows)]
    if !owned_catalog && let Some(root) = std::env::var_os("KHOR_HOME") {
        owned_catalog = catalog == Some(super::resident_store_path(Path::new(&root))?.as_path());
    }
    if !owned_catalog {
        return Err("the staged session host is outside its local catalog".into());
    }
    let image = Store::image_for_program(path)
        .map_err(|error| error.to_string())?
        .ok_or("the staged session host has no runtime lease")?;
    let expected = current()?.release;
    if image.role() != Role::SessionHost
        || image.version() != expected.version
        || !expected.contract.accepts(image.contract())
    {
        return Err("the staged session host disagrees with the running node".into());
    }
    Ok(HostImage {
        image,
        source: installed,
    })
}

fn select_embedded(
    asset: &EmbeddedAsset,
    installed: std::path::PathBuf,
) -> Result<HostImage, String> {
    let expected = current()?.release;
    let store = Store::session_hosts().map_err(|error| error.to_string())?;
    if let Some(id) = EMBEDDED_IMAGE.get()
        && let Ok(image) = store.hold(id)
    {
        return Ok(HostImage {
            image,
            source: installed,
        });
    }
    let image = store
        .publish_checked(
            Role::SessionHost,
            &expected.version,
            expected.contract.clone(),
            Default::default(),
            Source::Bytes(asset.bytes),
            |image| {
                let actual = inspect(image.path()).map_err(io::Error::other)?.release;
                if actual.role != Role::SessionHost
                    || actual.platform != expected.platform
                    || actual.version != expected.version
                    || !expected.contract.accepts(&actual.contract)
                    || !actual.embedded.is_empty()
                {
                    return Err(io::Error::other(
                        "embedded khor-session-host does not match this Khor runtime",
                    ));
                }
                Ok(())
            },
        )
        .map_err(|error| error.to_string())?;
    (asset.published)();
    if let Ok(id) = image.id() {
        let _ = EMBEDDED_IMAGE.set(id);
    }
    Ok(HostImage {
        image,
        source: installed,
    })
}
