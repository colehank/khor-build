//! Installation evidence only. Never run the discovered files or add them to
//! PATH. Desktop, native history, CLI, authentication and takeover are separate.
//! Source: deepseek-ai/deepseek-harness apps/desktop/scripts/{installer.nsh,
//! electron-builder-config.mjs}, production mac-arm64 and win-x64 0.3.0-rc.2.
use std::path::Path;

fn artifact(base: &Path, relative: &str) -> bool {
    let mut path = base.to_path_buf();
    let mut components = Path::new(relative).components().peekable();
    while let Some(component) = components.next() {
        path.push(component);
        if components.peek().is_some() && !directory(&path) {
            return false;
        }
    }
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() != 0)
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        }
        #[cfg(target_os = "macos")]
        {
            m.is_dir()
        }
    })
}

#[cfg(windows)]
pub(super) fn installed(root: &Path) -> Option<bool> {
    use std::ffi::OsString;
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    // The installer is per-user. Do not query the host's uninstall key for
    // a fixture, redirected home, or an unrelated device.
    if std::env::var_os("KHOR_VENDOR_HOME").is_some() {
        return None;
    }
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let profile: OsString = user
        .open_subkey("Volatile Environment")
        .ok()?
        .get_value("USERPROFILE")
        .ok()?;
    if !super::same_directory(root, Path::new(&profile)) {
        return None;
    }
    const UNINSTALL: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\1bf39983-50d0-5fe0-9ef4-cece76f67c5e";
    let key = user.open_subkey(UNINSTALL).ok()?;
    let display: String = key.get_value("DisplayName").ok()?;
    let publisher: String = key.get_value("Publisher").ok()?;
    let location: OsString = key.get_value("InstallLocation").ok()?;
    registration(&display, &publisher, Path::new(&location)).then_some(true)
}

#[cfg(windows)]
fn registration(display: &str, publisher: &str, location: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut parts = location.components();
    display == "DeepSeek Harness"
        && publisher == "Hangzhou DeepSeek Artificial Intelligence Co., Ltd."
        && matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        && matches!(parts.next(), Some(Component::RootDir))
        && parts.all(|p| matches!(p, Component::Normal(_)))
        && local_directory(location)
        && artifact(location, "DeepSeek Harness.exe")
        && artifact(location, "resources/app.asar")
        && artifact(location, "resources/runtime/cli/bin/dsh.cmd")
}

#[cfg(windows)]
fn local_directory(path: &Path) -> bool {
    let mut dir = std::path::PathBuf::new();
    for part in path.components() {
        dir.push(part);
        if matches!(part, std::path::Component::Normal(_)) && !directory(&dir) {
            return false;
        }
    }
    true
}

#[cfg(target_os = "macos")]
pub(super) fn installed(root: &Path) -> Option<bool> {
    let local = crate::adaptor::vendor_home(root).join("Applications");
    (bundle(&local)
        || (std::env::var_os("KHOR_VENDOR_HOME").is_none() && bundle(Path::new("/Applications"))))
    .then_some(true)
}

#[cfg(target_os = "macos")]
fn bundle(applications: &Path) -> bool {
    let app = applications.join("DeepSeek Harness.app");
    directory(&app)
        && artifact(&app, "Contents/MacOS/DeepSeek Harness")
        && artifact(&app, "Contents/Resources/app.asar")
        && artifact(&app, "Contents/Resources/runtime/cli/bin/dsh")
        && artifact(&app, "Contents/Info.plist")
        && identity(&app.join("Contents/Info.plist")) == Some(true)
}

#[cfg(target_os = "macos")]
fn identity(info: &Path) -> Option<bool> {
    use std::io::{Cursor, Read};
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(info)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let plist = plist::Value::from_reader(Cursor::new(bytes)).ok()?;
    let fields = plist.as_dictionary()?;
    Some(
        fields.get("CFBundleIdentifier")?.as_string()? == "com.deepseek.dsh"
            && fields.get("CFBundlePackageType")?.as_string()? == "APPL"
            && fields.get("CFBundleExecutable")?.as_string()? == "DeepSeek Harness",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn file(base: &Path, name: &str, data: &[u8]) {
        let path = base.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_checks_registered_product_and_payload() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let display = "DeepSeek Harness";
        let publisher = "Hangzhou DeepSeek Artificial Intelligence Co., Ltd.";
        let matches = || registration(display, publisher, base);
        file(base, ".dsh/sessions/example.jsonl", b"{}");
        file(base, "resources/runtime/cli/bin/dsh.cmd", b"cli only");
        assert!(!matches());
        file(base, "DeepSeek Harness.exe", b"name only");
        assert!(!matches());
        file(base, "resources/app.asar", b"payload");
        assert!(matches());
        assert!(!registration("DeepSeek", publisher, base));
        assert!(!registration(display, "Other", base));
        assert!(!registration(
            display,
            publisher,
            Path::new(r"\\server\other")
        ));
        assert!(!registration(display, publisher, Path::new("relative")));
        file(base, "resources/runtime/cli/bin/dsh.cmd", b"");
        assert!(!matches());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_checks_identity_and_payload_without_running_anything() {
        let temp = tempfile::tempdir().unwrap();
        let apps = temp.path();
        let contents = apps.join("DeepSeek Harness.app/Contents");
        file(apps, ".dsh/sessions/example.jsonl", b"{}");
        file(&contents, "Resources/runtime/cli/bin/dsh", b"cli only");
        assert!(!bundle(apps));
        file(&contents, "MacOS/DeepSeek Harness", b"name only");
        file(&contents, "Resources/app.asar", b"payload");
        let write = |id| {
            let xml = format!(
                r#"<plist version="1.0"><dict>
              <key>CFBundleIdentifier</key><string>{id}</string>
              <key>CFBundlePackageType</key><string>APPL</string>
              <key>CFBundleExecutable</key><string>DeepSeek Harness</string>
            </dict></plist>"#
            );
            file(&contents, "Info.plist", xml.as_bytes());
        };
        write("org.other.deepseek");
        assert!(!bundle(apps));
        write("com.deepseek.dsh");
        assert!(bundle(apps));
        fs::remove_file(contents.join("Resources/app.asar")).unwrap();
        assert!(!bundle(apps));
    }
}
