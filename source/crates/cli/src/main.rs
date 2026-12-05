//! Native terminal entry point for the shared command engine.
use khor_cli::start_web;

#[cfg(any(
    khor_embedded_node_server,
    khor_embedded_session_host,
    khor_embedded_keeper
))]
mod embedded_pages;
#[cfg(khor_embedded_node_server)]
static NODE_SERVER: &[u8] = include_bytes!(env!("KHOR_NODE_SERVER_BINARY"));
#[cfg(khor_embedded_session_host)]
static SESSION_HOST: &[u8] = include_bytes!(env!("KHOR_SESSION_HOST_BINARY"));
#[cfg(all(target_os = "linux", khor_embedded_keeper))]
static KEEPER: &[u8] = include_bytes!(env!("KHOR_KEEPER_BINARY"));

fn main() {
    #[cfg(all(target_os = "linux", khor_embedded_keeper))]
    khor_node::runtime_image::register_embedded_keeper(KEEPER, || {
        // SAFETY: include_bytes! puts this immutable, relocation-free array in the executable.
        unsafe { embedded_pages::release(KEEPER) }
    });
    #[cfg(khor_embedded_node_server)]
    khor_node::runtime_image::register_embedded_node_server(NODE_SERVER, || {
        // SAFETY: include_bytes! puts this immutable, relocation-free array in the executable.
        unsafe { embedded_pages::release(NODE_SERVER) }
    });
    #[cfg(khor_embedded_session_host)]
    khor_node::runtime_image::register_embedded_session_host(SESSION_HOST, || {
        // SAFETY: include_bytes! puts this immutable, relocation-free array in the executable.
        unsafe { embedded_pages::release(SESSION_HOST) }
    });
    #[cfg(feature = "net-diagnostics")]
    if let Some(mode) = std::env::var_os("KHOR_NET_DIAGNOSTICS") {
        let lifecycle_only = mode == "lifecycle";
        let filter = if lifecycle_only {
            "off"
        } else {
            "khor_net_samples=debug"
        };
        if tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(true)
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .try_init()
            .is_ok()
        {
            eprintln!(
                "[khor-net-diagnostics] mode={} samples={}",
                if lifecycle_only { "lifecycle" } else { "full" },
                if lifecycle_only { "off" } else { "debug" },
            );
        }
    }
    if let Some(code) = khor_commands::console_main_if_requested(start_web) {
        std::process::exit(code);
    }
    let code = khor_commands::run_cli(start_web, write);
    std::process::exit(code);
}

/// Native pipe handling belongs to the process entry point, never embedded requests.
fn write(stderr: bool, text: &str) {
    use std::io::Write;
    if stderr {
        let _ = std::io::stderr().lock().write_all(text.as_bytes());
        return;
    }
    if let Err(error) = std::io::stdout().lock().write_all(text.as_bytes()) {
        if error.kind() == std::io::ErrorKind::BrokenPipe {
            #[cfg(unix)]
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                libc::raise(libc::SIGPIPE);
            }
            std::process::exit(141);
        }
        panic!("failed printing to stdout: {error}");
    }
}
