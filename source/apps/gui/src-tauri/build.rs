#[path = "../ui_revision.rs"]
mod ui_revision;

fn main() {
    let dist = std::path::Path::new("../dist");
    println!("cargo::rerun-if-changed={}", dist.display());
    println!(
        "cargo::rustc-env=KHOR_UI_REVISION={}",
        ui_revision::read(dist)
    );
    tauri_build::build()
}
