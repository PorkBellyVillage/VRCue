use super::*;
use serde_json::json;

#[tokio::test]
#[ignore = "optional anonymous GitHub API check, no download"]
async fn public_metadata() {
    match latest(&Preferences::default()).await {
        Ok(Some(package)) => println!("New public package: {}", package.version),
        Ok(None) => println!("No newer version"),
        Err(Issue::Unavailable) => println!("GitHub returned 404: no public release"),
        Err(issue) => panic!("Failed to check GitHub: {issue:?}"),
    }
}

fn release() -> serde_json::Value {
    json!({
        "tag_name": "v0.10.0", "body": "Release notes", "prerelease": false, "draft": false,
        "assets": [
            {"name":"VRCue-0.10.0-windows-x64.zip", "state":"uploaded", "size":1000},
            {"name":"VRCue-0.10.0-windows-x64.zip.sha256", "state":"uploaded", "size":100},
            {"name":"VRCue-0.10.0-windows-x64-setup.exe", "state":"uploaded", "size":800},
            {"name":"VRCue-0.10.0-windows-x64-setup.exe.sha256", "state":"uploaded", "size":120}
        ]
    })
}

#[test]
fn compares_numeric_versions_and_never_downgrades() {
    let bytes = release().to_string();
    let pkg = select(bytes.as_bytes(), "0.9.9").unwrap().unwrap();
    assert_eq!(pkg.version, "0.10.0");
    assert_eq!(pkg.size, 1000);
    assert_eq!(pkg.notes, "Release notes");
    for current in ["0.10.0", "0.10.1", "1.0.0"] {
        assert!(select(bytes.as_bytes(), current).unwrap().is_none());
    }
}

#[test]
fn rejects_prereleases_malformed_tags_and_partial_uploads() {
    for tag in ["v0.10", "0.10.0-alpha", "v0.10.0+build", "../latest"] {
        let mut data = release();
        data["tag_name"] = json!(tag);
        assert!(select(data.to_string().as_bytes(), "0.9.0").is_err());
    }
    for field in ["draft", "prerelease"] {
        let mut data = release();
        data[field] = json!(true);
        assert!(select(data.to_string().as_bytes(), "0.9.0").is_err());
    }
    let mut data = release();
    data["assets"][0]["state"] = json!("new");
    assert!(select(data.to_string().as_bytes(), "0.9.0").is_err());
    let mut data = release();
    data["assets"][1]["name"] = json!("other.sha256");
    assert!(select(data.to_string().as_bytes(), "0.9.0").is_err());
}

#[test]
fn restricts_redirects_and_cross_checks_the_asset_digest() {
    for url in [
        "http://github.com",
        "https://github.com.example.com",
        "https://github.com:1234",
        "https://github.com@localhost",
    ] {
        assert!(!trusted(&Url::parse(url).unwrap()));
    }
    assert!(trusted(
        &Url::parse("https://release-assets.githubusercontent.com/download").unwrap()
    ));
    let sha = "a".repeat(64);
    let bytes = format!("{sha}  archive.zip\n");
    assert_eq!(
        expected(
            bytes.as_bytes(),
            "archive.zip",
            Some(&format!("sha256:{sha}"))
        )
        .unwrap(),
        sha
    );
    assert!(expected(bytes.as_bytes(), "archive.zip", Some("sha256:abcd")).is_err());
    assert!(expected(bytes.as_bytes(), "other.zip", None).is_err());
    assert!(expected(b"bad  archive.zip", "archive.zip", None).is_err());
}

#[tokio::test]
async fn verifies_actual_download_length_and_bytes() {
    let response = || Response::from(tauri::http::Response::new("test package"));
    let sha = format!("{:x}", Sha256::digest("test package"));
    let mut progress = 0;
    let file = tempfile::tempfile().unwrap();
    let saved = receive(response(), 12, &sha, file, |n| progress = n)
        .await
        .unwrap();
    assert_eq!(progress, 12);
    assert_eq!(saved.metadata().unwrap().len(), 12);
    for (size, hash) in [(11, sha.as_str()), (13, &sha), (12, "invalid")] {
        assert!(matches!(
            receive(
                response(),
                size,
                hash,
                tempfile::tempfile().unwrap(),
                |_| {}
            )
            .await,
            Err(Issue::Integrity)
        ));
    }
}
