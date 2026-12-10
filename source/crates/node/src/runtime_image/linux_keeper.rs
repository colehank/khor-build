use super::{EmbeddedAsset, HostImage, Role, Source, Store, host_at, node_server};
use std::{io, path::Path, process::Command, sync::OnceLock};

static EMBEDDED: OnceLock<EmbeddedAsset> = OnceLock::new();

pub fn register(bytes: &'static [u8], published: fn()) {
    let _ = EMBEDDED.set(EmbeddedAsset { bytes, published });
}

pub(crate) fn start(root: &Path, watched: &Path, cli: &HostImage) -> Result<(), String> {
    let Some(asset) = EMBEDDED.get() else {
        return Ok(());
    };
    let server = node_server::for_cli(cli)?.ok_or("embedded keeper needs the bundled node")?;
    let host = server
        .session_host
        .as_ref()
        .ok_or("embedded keeper needs the bundled session host")?;
    let keeper = Store::keepers()
        .and_then(|store| {
            store.publish(
                Role::Keeper,
                server.server.image.version(),
                server.server.image.contract().clone(),
                server.server.image.embedded().clone(),
                Source::Bytes(asset.bytes),
            )
        })
        .map_err(|error| error.to_string())?;
    (asset.published)();
    let mut command = Command::new(keeper.path());
    khor_runtime::linux_keeper::configure(
        &mut command,
        root,
        watched,
        &server.server.source,
        [&cli.image, &server.server.image, &host.image],
        khor_catalog::lang::current() == khor_catalog::lang::Lang::Zh,
    )
    .map_err(|error| error.to_string())?;
    use std::os::unix::process::CommandExt;
    keeper
        .lease()
        .attach_host(&mut command)
        .map_err(|error| error.to_string())?;
    Err(command.exec().to_string())
}

/// Stage a changed installation while the current node remains online.
pub(super) fn prepare_if_requested() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("_prepare_keeper")) {
        return;
    }
    let result = (|| {
        let source = args.next().ok_or("missing keeper candidate path")?;
        let source = Path::new(&source);
        if !source.is_absolute() || args.next().is_some() {
            return Err("expected one absolute keeper candidate path".to_owned());
        }
        let image = host_at(source)?;
        if image.image.role() != Role::Cli {
            return Err("keeper candidate is not a CLI image".into());
        }
        serde_json::to_writer(io::stdout().lock(), image.path().as_os_str())
            .map_err(|error| error.to_string())
    })();
    match result {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
