use tauri::{Emitter, Manager};

/// A browsing child makes the native main window cease to be a Tauri
/// WebviewWindow. Settings still belong in that same native window.
pub(crate) fn show_settings_for(
    app: &tauri::AppHandle,
    pane: Option<String>,
    machine: Option<String>,
) -> tauri::Result<()> {
    let main = app
        .get_window("main")
        .ok_or_else(|| std::io::Error::other("main application window is unavailable"))?;
    main.show()?;
    main.unminimize()?;
    main.set_focus()?;
    main.emit(
        "settings:open",
        serde_json::json!({ "pane": pane, "machine": machine }),
    )
}
