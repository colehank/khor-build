//! Machine resident, launched by the CLI keeper.
fn main() -> std::process::ExitCode {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: this is the native entry, before process setup starts any threads.
    unsafe {
        khor_runtime::prepare_process_allocator();
    }
    khor_node::runtime_image::process_entry();
    if let Some(code) = khor_commands::native_worker_if_requested()
        .or_else(|| khor_commands::console_worker_if_requested(khor_cli::start_web))
    {
        return std::process::ExitCode::from(code as u8);
    }
    khor_node::secret::answer_askpass_if_asked();
    let mut args = std::env::args_os().skip(1);
    if !khor_node::keeper::is_inner() || !args.next().is_some_and(|word| word == "serve") {
        eprintln!("start the machine node with khor serve");
        return std::process::ExitCode::FAILURE;
    }
    let root = khor_node::Node::root_from_env();
    khor_node::config::apply_lang(&root);
    let result = khor_commands::serve_resident(root, khor_cli::start_web);
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
