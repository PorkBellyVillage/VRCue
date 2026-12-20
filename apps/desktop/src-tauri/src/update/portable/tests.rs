use super::*;
use std::io::Write;

fn installation() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        APP,
        "Tools/VRCueHost.exe",
        "unins000.exe",
        "unins000.dat",
        "Tools/custom",
        "Cache/video",
        "Data/VRCue.sqlite3",
        "Runtime/WebView2/profile",
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "old").unwrap();
    }
    dir
}

fn archive(extra: Option<&str>) -> fs::File {
    let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    for name in FILES.lines().chain(extra) {
        zip.start_file(
            format!("VRCue/{name}"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"new").unwrap();
    }
    zip.finish().unwrap()
}

fn verify_preserved(root: &Path) {
    for name in [
        "unins000.exe",
        "unins000.dat",
        "Tools/custom",
        "Cache/video",
        "Data/VRCue.sqlite3",
        "Runtime/WebView2/profile",
    ] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"old");
    }
}

#[test]
fn installs_only_package_files_and_preserves_existing_data() {
    let dir = installation();
    let root = dir.path();
    let stage = prepare(root, archive(None)).unwrap();
    assert!(valid_name(
        stage.path().file_name().unwrap().to_str().unwrap()
    ));
    assert!(packaged_files(root, stage.path()).unwrap());
    replace(root, stage.path(), || Ok(())).unwrap();
    for name in FILES.lines() {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"new");
    }
    verify_preserved(root);
}

#[test]
fn refuses_unknown_or_unsafe_files() {
    let dir = installation();
    for name in ["Data/VRCue.sqlite3", "../test", "Tools/extra.exe"] {
        assert!(matches!(
            prepare(dir.path(), archive(Some(name))),
            Err(Issue::Package)
        ));
    }
    assert!(!valid_name(".vrcue-update-../app"));
    verify_preserved(dir.path());
}

#[test]
fn restores_old_version_on_locked_file_or_failed_restart() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = installation();
    let root = dir.path();
    let stage = prepare(root, archive(None)).unwrap();
    let locked = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(root.join("Tools/VRCueHost.exe"))
        .unwrap();
    assert!(
        replace(root, stage.path(), || panic!(
            "must not restart during swap"
        ))
        .is_err()
    );
    drop(locked);
    assert_eq!(fs::read(root.join(APP)).unwrap(), b"old");
    assert!(replace(root, stage.path(), || anyhow::bail!("launch failed")).is_err());
    for name in [APP, "Tools/VRCueHost.exe"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"old");
    }
    assert!(!root.join("Tools/deno.exe").exists());
    verify_preserved(root);
}

#[test]
#[ignore = "requires the locally built release ZIP"]
fn packaged_archive() {
    let zip = format!(
        "../../../out/VRCue-{}-windows-x64.zip",
        env!("CARGO_PKG_VERSION")
    );
    let dir = installation();
    let root = dir.path();
    let stage = prepare(root, fs::File::open(zip).unwrap()).unwrap();
    replace(root, stage.path(), || Ok(())).unwrap();
    verify_preserved(root);
    for row in fs::read_to_string(root.join("Checksums.sha256"))
        .unwrap()
        .lines()
    {
        use sha2::{Digest, Sha256};
        let (sha, name) = row.split_once("  ").unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(fs::read(root.join(name)).unwrap())),
            sha
        );
    }
}
