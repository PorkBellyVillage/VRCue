//! Explicit, opt-in field diagnostics. Standard cargo test is always offline.
//! Request media metadata. When HEAD is unsupported the open GET is dropped immediately.
use crate::{
    model::{Preferences, Source},
    network,
    paths::Layout,
    sources,
};
use anyhow::{Context, Result, ensure};
use std::path::Path;

async fn metadata(raw: &str) -> Result<()> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let qa = target.join("qa");
    std::fs::create_dir_all(&qa)?;
    let dir = tempfile::tempdir_in(qa)?;
    let mut paths = Layout::at(dir.path())?;
    paths.tools = target.join("portable-tools");
    let source = Source::parse(raw, "")?;
    let prefs = Preferences::default();
    let route = network::route(&prefs, &source.url, 0).await?;
    println!(
        "{} via {}",
        source.host,
        if route.is_some() {
            "system proxy"
        } else {
            "system direct"
        }
    );
    let resolved = sources::resolve(&source, &prefs, &paths, 0).await?;
    ensure!(!resolved.private, "public test must be anonymous");
    let probe = network::probe(
        &source,
        &resolved.url,
        &prefs,
        0,
        network::ProbeRules {
            local: false,
            access: &Default::default(),
        },
        resolved.agent,
    )
    .await?;
    let dest = probe
        .target
        .url
        .host_str()
        .context("missing media hostname")?;
    println!(
        "{} {} bytes={} ranged={}",
        dest, probe.mime, probe.size, probe.ranged
    );
    ensure!(probe.size > 0, "empty source");
    Ok(())
}

#[tokio::test]
#[ignore = "optional online request to public PyPyDance API"]
async fn public_pypy() -> Result<()> {
    metadata("http://api.pypy.dance/video?id=3851").await
}

#[tokio::test]
#[ignore = "optional anonymous YouTube metadata via packaged helper tools"]
async fn public_youtube() -> Result<()> {
    metadata("https://www.youtube.com/watch?v=aqz-KE-bpKQ").await
}
