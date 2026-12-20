//! Native messaging host, invoked by the explicitly registered browser extension.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use vrcue_bridge::pipe::{self, Channel};
#[tokio::main]
async fn main() {
    // Stdout is exclusively the native-messaging protocol. Never print errors or inputs.
    let result = run()
        .await
        .unwrap_or_else(|_| json!({"ok":false,"error":"unavailable"}));
    let bytes = serde_json::to_vec(&result).unwrap();
    let mut out = tokio::io::stdout();
    let _ = out.write_u32_le(bytes.len() as u32).await;
    let _ = out.write_all(&bytes).await;
    let _ = out.flush().await;
}
async fn run() -> Result<Value> {
    let exe = std::env::current_exe()?;
    let root = exe
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| anyhow::anyhow!("No root"))?;
    let id = std::fs::read_to_string(root.join("Extensions/YouTube/id.txt"))?;
    let origin = format!("chrome-extension://{}/", id.trim());
    ensure!(
        std::env::args().nth(1).as_deref() == Some(&origin),
        "Origin mismatch"
    );
    let mut stdin = tokio::io::stdin();
    let request: Value = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        pipe::receive(&mut stdin, 256 * 1024),
    )
    .await??;
    let mut server = pipe::open(root, Channel::Browser).await?;
    pipe::send(&mut server, &request, 256 * 1024).await?;
    let reply: Value = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        pipe::receive(&mut server, 4096),
    )
    .await??;
    Ok(reply)
}
