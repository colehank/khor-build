fn main() {
    embed("KHOR_SESSION_HOST_BINARY", "khor_embedded_session_host");
    embed("KHOR_NODE_SERVER_BINARY", "khor_embedded_node_server");
    embed("KHOR_KEEPER_BINARY", "khor_embedded_keeper");
}

fn embed(variable: &str, cfg: &str) {
    println!("cargo::rustc-check-cfg=cfg({cfg})");
    println!("cargo::rerun-if-env-changed={variable}");
    if let Some(path) = std::env::var_os(variable) {
        let path = std::fs::canonicalize(path)
            .unwrap_or_else(|error| panic!("invalid {variable}: {error}"));
        println!("cargo::rerun-if-changed={}", path.display());
        println!("cargo::rustc-env={variable}={}", path.display());
        println!("cargo::rustc-cfg={cfg}");
    }
}
