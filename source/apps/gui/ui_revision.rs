use std::path::Path;

/// Build the receipt shared by the app, the Web response and release checks.
pub fn read(dist: &Path) -> String {
    let index = dist.join("index.html");
    let html = std::fs::read_to_string(&index).unwrap_or_else(|error| {
        panic!(
            "reading {}: {error}. Build the frontend with npm run build in apps/gui.",
            index.display()
        )
    });
    let entry = html
        .split("src=\"")
        .filter_map(|part| part.split('"').next())
        .find(|part| part.starts_with("/assets/index-") && part.ends_with(".js"))
        .expect("the frontend has no index script");
    let script = dist.join(entry.trim_start_matches('/'));
    assert!(
        script.is_file(),
        "the index script is missing: {}",
        script.display()
    );
    format!("khor-ui-assets:{entry}")
}
