//! Public boundary checks. No worker threads or public network access.
use anyhow::Result;
use vrcue_core::{
    Core,
    model::{DownloadLimits, GroupChange, Source},
    paths::Layout,
};

#[test]
fn group_download_limits_survive_rename_restart_reset_and_undo() -> Result<()> {
    let root = tempfile::tempdir()?;
    let c = Core::open(Layout::at(root.path())?)?;
    let key = c
        .change_group(GroupChange {
            action: "create".into(),
            name: "Local video".into(),
            ..Default::default()
        })?
        .key;
    let change = |download| GroupChange {
        action: "download".into(),
        key: key.clone(),
        download,
        ..Default::default()
    };
    let limits = Some(DownloadLimits {
        jobs: 1,
        threads: 32,
    });
    c.change_group(change(limits))?;
    c.change_group(GroupChange {
        action: "rename".into(),
        key: key.clone(),
        name: "Renamed".into(),
        ..Default::default()
    })?;
    drop(c);
    let c = Core::open(Layout::at(root.path())?)?;
    let saved = || {
        c.sources()
            .groups
            .into_iter()
            .find(|g| g.key == key)
            .unwrap()
            .download
    };
    assert_eq!(saved(), limits);
    assert!(
        c.change_group(change(Some(DownloadLimits {
            jobs: 1,
            threads: 33
        })))
        .is_err()
    );
    assert_eq!(saved(), limits);
    c.change_group(change(None))?;
    assert_eq!(saved(), None);
    c.change_group(GroupChange {
        action: "undo".into(),
        ..Default::default()
    })?;
    assert_eq!(saved(), limits);
    Ok(())
}

#[test]
fn secrets_never_enter_views_and_clearing_login_survives_restart() -> Result<()> {
    let root = tempfile::tempdir()?;
    {
        let c = Core::open(Layout::at(root.path())?)?;
        c.set_login(Some(
            ".youtube.com\tTRUE\t/\tTRUE\t2000000000\tKEY\tTEST-COOKIE-ONLY",
        ))?;
        assert!(c.snapshot()?.logged_in);
        let id = c.add(
            "https://media.example.test/v.mp4?token=TEST-URL-ONLY",
            "",
            None,
        )?;
        let payload = serde_json::json!([
            c.snapshot()?,
            c.item(&id)?,
            c.library(Default::default()),
            c.sources()
        ]);
        for secret in [
            "TEST-COOKIE-ONLY",
            "TEST-URL-ONLY",
            "origin",
            "validator",
            "blocks",
        ] {
            assert!(!payload.to_string().contains(secret));
        }
        let fields = &payload[0]["prefs"];
        assert!(fields.get("queueDepth").is_none());
        assert!(fields["logDays"].as_u64().is_some());
        assert_eq!(payload[1]["group"], "pending");
    }
    {
        let c = Core::open(Layout::at(root.path())?)?;
        assert!(c.snapshot()?.logged_in);
        c.set_login(None)?;
    }
    let c = Core::open(Layout::at(root.path())?)?;
    assert!(!c.snapshot()?.logged_in);
    assert_eq!(c.library(Default::default()).total, 1);
    Ok(())
}

#[test]
fn unknown_hosts_stay_pending_and_batch_rules_apply_only_to_new_tasks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let c = Core::open(Layout::at(root.path())?)?;
    let hosts = vec![
        "videos.example.test".to_owned(),
        "cdn.example.test".to_owned(),
    ];
    for h in &hosts {
        c.observe_url(&format!("https://{h}/intro.mp4"))?
    }
    assert_eq!(c.snapshot()?.pending, 2);
    assert_eq!(c.library(Default::default()).total, 0);
    let r = c.change_group(GroupChange {
        action: "create".into(),
        hosts: hosts.clone(),
        name: "临时演示".into(),
        policy: Some(12),
        ..Default::default()
    })?;
    let id = c.add_recent(&hosts[0])?;
    assert_eq!(c.item(&id)?.policy, 12);
    c.change_group(GroupChange {
        action: "policy".into(),
        policy: Some(0),
        key: r.key,
        ..Default::default()
    })?;
    let next = c.add_recent(&hosts[1])?;
    assert_eq!(c.item(&next)?.policy, 0);
    assert_eq!(c.item(&id)?.policy, 12);
    c.change_group(GroupChange {
        action: "domainPolicy".into(),
        hosts: hosts.clone(),
        policy: Some(-1),
        ..Default::default()
    })?;
    for h in hosts {
        c.observe_url(&format!("https://{h}/only-record.mp4"))?;
        assert!(c.add_recent(&h).is_err());
    }
    assert_eq!(c.library(Default::default()).total, 2);
    assert_eq!(c.snapshot()?.pending, 0);
    assert!(!c.sources().domains.iter().any(|d| d.recent));
    Ok(())
}

#[test]
fn equivalent_youtube_entries_share_a_key_but_distinct_queries_keep_identity() -> Result<()> {
    let a = Source::parse("https://youtu.be/BaW_jenozKc?t=1", "")?;
    let b = Source::parse("https://www.youtube.com/watch?v=BaW_jenozKc&list=demo", "")?;
    let c = Source::parse("https://m.youtube.com/shorts/BaW_jenozKc", "")?;
    assert_eq!(a.id, b.id);
    assert_eq!(a.id, c.id);
    assert_eq!(
        a.url.as_str(),
        "https://www.youtube.com/watch?v=BaW_jenozKc"
    );
    assert_ne!(
        Source::parse("https://example.test/a?q=1", "")?.id,
        Source::parse("https://example.test/a?q=2", "")?.id
    );
    assert!(Source::parse("https://user:pass@example.test", "").is_err());
    Ok(())
}

#[test]
fn wanna_dance_mirrors_share_only_the_same_song() -> Result<()> {
    let base = "http://api.udon.dance/Api/Songs/play?";
    let read = |param: &str| Source::parse(&format!("{base}{param}"), "");
    let plain = read("id=43")?;
    let via = read("node=cn&id=43")?;
    assert_eq!(plain.title, "WannaDance-43");
    assert_eq!(plain.id, via.id);
    assert_eq!(plain.id, read("id=43&node=global")?.id);
    assert_eq!(via.url.query(), Some("node=cn&id=43"));
    for param in [
        "id=44",
        "id=43&format=hd",
        "node=cn&id=43&token=x",
        "node=cn&node=hk&id=43",
        "id=43&id=43",
        "id=43&node=us-2",
    ] {
        assert_ne!(plain.id, read(param)?.id, "{param}");
    }
    assert_ne!(
        Source::parse("http://different.example/Api/Songs/play?node=cn&id=43", "")?.id,
        Source::parse("http://different.example/Api/Songs/play?id=43", "")?.id
    );
    Ok(())
}

#[test]
fn failed_folder_preparation_leaves_rules_and_unrelated_files_untouched() -> Result<()> {
    let root = tempfile::tempdir()?;
    let c = Core::open(Layout::at(root.path())?)?;
    let existing = root.path().join("Cache/Pending/Temporary");
    std::fs::remove_dir(&existing)?;
    std::fs::write(&existing, b"keep me")?;
    let operation = GroupChange {
        action: "create".into(),
        hosts: vec!["new.example.test".into()],
        name: "existing".into(),
        ..Default::default()
    };
    assert!(c.change_group(operation).is_err());
    assert_eq!(std::fs::read(&existing)?, b"keep me");
    assert_eq!(c.sources().groups.len(), 5);
    assert!(
        !c.sources()
            .domains
            .iter()
            .any(|d| d.info.host == "new.example.test")
    );
    drop(c);
    std::fs::remove_file(existing)?;
    assert_eq!(
        Core::open(Layout::at(root.path())?)?.sources().groups.len(),
        5
    );
    Ok(())
}

#[tokio::test]
async fn dudufit_upgrade_reuses_existing_files_and_keeps_expiry() -> Result<()> {
    use vrcue_core::model::{Catalog, Media, Status};
    let temp = tempfile::tempdir()?;
    let paths = Layout::at(temp.path())?;
    let url = "https://api.dudufit.dance/api/v1/videos/2414?cdn=jpn";
    let source = Source::parse(url, "")?;
    let id = source.id.clone();
    let mut previous = Catalog::default();
    previous.assign(&source.host, "pending")?;
    previous.groups.retain(|g| g.key != "dudufit");
    let mut media = Media::new(&source, 24, String::new(), String::new(), false);
    media.kind.clear();
    media.status = Status::Complete;
    media.size = 5;
    media.saved = 5;
    media.relative = media.filename(&previous);
    let old = temp.path().join("Cache").join(&media.relative);
    let mut serialized = serde_json::to_value(previous)?;
    serialized.as_object_mut().unwrap().remove("version");
    {
        let c = Core::open(Layout::at(temp.path())?)?;
        std::fs::write(&old, b"cache")?;
        let db = rusqlite::Connection::open(paths.data.join("VRCue.sqlite3"))?;
        db.execute(
            "INSERT OR REPLACE INTO config VALUES('catalog',?1)",
            [serialized.to_string()],
        )?;
        db.execute(
            "INSERT INTO media VALUES(?1,?2)",
            [&id, &serde_json::to_string(&media)?],
        )?;
        drop(c);
    }
    let next = Core::open(paths)?;
    let queued = next.add("https://api.dudufit.dance/api/v1/videos/2414", "", None)?;
    assert_eq!(id, queued);
    let card = next.item(&id)?;
    assert_eq!(card.group, "dudufit");
    assert_eq!(card.policy, 24);
    assert!(!old.exists());
    assert_eq!(
        std::fs::read(temp.path().join("Cache").join(&card.relative))?,
        b"cache"
    );
    assert_eq!(
        next.folder("item", &id)?,
        temp.path().join("Cache/DuDuFit/Temporary")
    );
    let fresh = next.add("https://api.dudufit.dance/api/v1/videos/2412", "", None)?;
    assert_eq!(next.item(&fresh)?.policy, 0);
    Ok(())
}
