//! Rust side of the Android native adapter: original-file opening, system
//! links, haptics, system-bar glyphs and the SAF directory picker. The
//! renderer only submits app-owned job IDs or validated URLs; directory
//! picks are copied into a private cache batch here and staged by the GUI
//! under the same rules as the iOS document picker.
#[cfg(target_os = "android")]
struct Files<R: tauri::Runtime>(tauri::plugin::PluginHandle<R>);

#[cfg(target_os = "android")]
pub struct PickedFolders {
    pub paths: Vec<String>,
    pub batches: Vec<String>,
}

pub fn init<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("khor-files")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle = _api.register_android_plugin("cloud.khor.files", "KhorFilesPlugin")?;
                _app.manage(Files(handle));
            }
            Ok(())
        })
        .build()
}
#[cfg(target_os = "android")]
pub fn open<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: &std::path::Path,
) -> Result<(), String> {
    use tauri::Manager;
    app.state::<Files<R>>()
        .0
        .run_mobile_plugin::<serde_json::Value>(
            "open",
            serde_json::json!({"path":path.to_string_lossy()}),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub async fn pick_folders<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<PickedFolders, String> {
    use tauri::Manager;
    let value = app
        .state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>("pickFolders", serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())?;
    let paths = value
        .get("paths")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let batches = value
        .get("batches")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(PickedFolders { paths, batches })
}

/// Hands an app-owned cache file to Android's Sharesheet.
#[cfg(target_os = "android")]
pub async fn share<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: &std::path::Path,
) -> Result<(), String> {
    use tauri::Manager;
    app.state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>(
            "share",
            serde_json::json!({ "path": path.to_string_lossy() }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub async fn open_url<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    url: &str,
) -> Result<(), String> {
    use tauri::Manager;
    app.state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>("openUrl", serde_json::json!({ "url": url }))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub async fn save_as<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: &std::path::Path,
    name: &str,
) -> Result<bool, String> {
    use tauri::Manager;
    let path = path.to_string_lossy();
    let value = app
        .state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>(
            "saveAs",
            serde_json::json!({ "path": path, "name": name }),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(value
        .get("saved")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false))
}

#[cfg(target_os = "android")]
pub async fn pick_file<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<Option<String>, String> {
    use tauri::Manager;
    let value = app
        .state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>("pickFile", serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())?;
    Ok(value
        .get("path")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned))
}

#[cfg(target_os = "android")]
pub async fn vibrate<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    kind: &str,
) -> Result<(), String> {
    use tauri::Manager;
    app.state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>(
            "vibrate",
            serde_json::json!({ "kind": kind }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
pub async fn set_system_bars<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    dark: Option<bool>,
) -> Result<(), String> {
    use tauri::Manager;
    app.state::<Files<R>>()
        .0
        .run_mobile_plugin_async::<serde_json::Value>(
            "setSystemBars",
            serde_json::json!({ "dark": dark }),
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}
