//! Fetch only the public, stable Windows package. Never take a URL from IPC.
use super::Issue;
use reqwest::{Client, Response, StatusCode, Url, header};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, time::Duration};
use tokio::io::AsyncWriteExt;
use vrcue_core::model::Preferences;

const REPO: &str = "PorkBellyVillage/VRCue";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_ZIP: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Serialize)]
pub(super) struct Package {
    pub version: String,
    notes: String,
    size: u64,
    #[serde(skip)]
    tag: String,
    #[serde(skip)]
    digest: Option<String>,
}

fn archive(version: &str) -> String {
    format!("VRCue-{version}-windows-x64.zip")
}

pub(super) fn page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

fn select(data: &[u8], current: &str) -> Result<Option<Package>, Issue> {
    let release: Release = serde_json::from_slice(data).map_err(|_| Issue::Package)?;
    if release.draft || release.prerelease {
        return Err(Issue::Package);
    }
    let tag = release.tag_name;
    let version =
        Version::parse(tag.strip_prefix('v').unwrap_or(&tag)).map_err(|_| Issue::Package)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(Issue::Package);
    }
    if version <= Version::parse(current).map_err(|_| Issue::Package)? {
        return Ok(None);
    }
    let version = version.to_string();
    let name = archive(&version);
    let asset = |name: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name == name && a.state == "uploaded")
            .ok_or(Issue::Package)
    };
    let zip = asset(&name)?;
    let checksum = asset(&format!("{name}.sha256"))?;
    if !(1..=MAX_ZIP).contains(&zip.size) || !(1..=1024).contains(&checksum.size) {
        return Err(Issue::Package);
    }
    let notes = release.body.unwrap_or_default();
    Ok(Some(Package {
        version,
        tag,
        notes: notes.trim().chars().take(6000).collect(),
        size: zip.size,
        digest: zip.digest.clone(),
    }))
}

fn trusted(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

async fn get(prefs: &Preferences, address: &str) -> Result<Response, Issue> {
    let mut url = Url::parse(address).map_err(|_| Issue::Network)?;
    for _ in 0..5 {
        if !trusted(&url) {
            return Err(Issue::Network);
        }
        let mut builder = Client::builder()
            .no_proxy()
            .https_only(true)
            .user_agent(concat!("VRCue/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30));
        if let Some(proxy) = vrcue_core::proxy_route(prefs, &url, prefs.media_port)
            .await
            .map_err(|_| Issue::Network)?
        {
            builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| Issue::Network)?);
        }
        let mut request = builder
            .build()
            .map_err(|_| Issue::Network)?
            .get(url.clone());
        if url.host_str() == Some("api.github.com") {
            request = request.header(header::ACCEPT, "application/vnd.github+json");
        }
        let response = request.send().await.map_err(|_| Issue::Network)?;
        match response.status() {
            StatusCode::OK => return Ok(response),
            StatusCode::NOT_FOUND => return Err(Issue::Unavailable),
            StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => return Err(Issue::Limited),
            status if status.is_redirection() => {
                url = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| url.join(s).ok())
                    .ok_or(Issue::Network)?;
            }
            _ => return Err(Issue::Network),
        }
    }
    Err(Issue::Network)
}

async fn small(prefs: &Preferences, url: &str, max: usize) -> Result<Vec<u8>, Issue> {
    let mut response = get(prefs, url).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Issue::Network)? {
        if bytes.len() + chunk.len() > max {
            return Err(Issue::Package);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn latest(prefs: &Preferences) -> Result<Option<Package>, Issue> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let bytes = tokio::time::timeout(Duration::from_secs(20), small(prefs, &url, 1024 * 1024))
        .await
        .map_err(|_| Issue::Network)??;
    select(&bytes, CURRENT)
}

fn expected(bytes: &[u8], name: &str, digest: Option<&str>) -> Result<String, Issue> {
    let value = std::str::from_utf8(bytes).map_err(|_| Issue::Integrity)?;
    let (sha, filename) = value.trim().split_once("  ").ok_or(Issue::Integrity)?;
    if filename != name
        || sha.len() != 64
        || !sha.bytes().all(|c| c.is_ascii_hexdigit())
        || digest.is_some_and(|s| !s.eq_ignore_ascii_case(&format!("sha256:{sha}")))
    {
        return Err(Issue::Integrity);
    }
    Ok(sha.to_ascii_lowercase())
}

pub(super) async fn download(
    package: &Package,
    prefs: &Preferences,
    file: File,
    progress: impl Fn(u64),
) -> Result<File, Issue> {
    let name = archive(&package.version);
    let url = format!(
        "https://github.com/{REPO}/releases/download/{}/{name}",
        package.tag
    );
    let bytes = small(prefs, &format!("{url}.sha256"), 1024).await?;
    let checksum = expected(&bytes, &name, package.digest.as_deref())?;
    let response = get(prefs, &url).await?;
    receive(response, package.size, &checksum, file, progress).await
}

async fn receive(
    mut response: Response,
    size: u64,
    checksum: &str,
    file: File,
    mut progress: impl FnMut(u64),
) -> Result<File, Issue> {
    let mut file = tokio::fs::File::from_std(file);
    let mut received = 0;
    let mut sha = Sha256::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Issue::Network)? {
        received += chunk.len() as u64;
        if received > size {
            return Err(Issue::Integrity);
        }
        file.write_all(&chunk).await.map_err(|_| Issue::Disk)?;
        sha.update(&chunk);
        progress(received);
    }
    if received != size || format!("{:x}", sha.finalize()) != checksum {
        return Err(Issue::Integrity);
    }
    file.flush().await.map_err(|_| Issue::Disk)?;
    Ok(file.into_std().await)
}

#[cfg(test)]
mod tests;
