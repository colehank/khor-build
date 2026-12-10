//! Read the running simulator node through the ordinary desktop IPC client.
use std::path::PathBuf;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("expected the simulator's Khor store")?;
    let view = khor_node::NodeClient::new(&root)
        .connections()
        .await
        .map_err(|error| format!("{error:?}"))?;
    println!(
        "{}",
        serde_json::to_string(&view).map_err(|e| e.to_string())?
    );
    Ok(())
}
