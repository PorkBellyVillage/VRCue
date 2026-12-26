//! Tests never contact a public site. The origin controls both validators and timing.
use anyhow::{Result, bail};
use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, Response, header},
    routing::get,
};
use bytes::Bytes;
use reqwest::Client;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};
use vrcue_bridge::protocol::{Access, Reply, Request, local_link};
use vrcue_core::{
    Core,
    model::{BLOCK, DownloadLimits, GroupChange, Status},
    paths::Layout,
};
#[derive(Clone)]
struct Origin {
    body: Bytes,
    calls: Arc<AtomicUsize>,
    range_bytes: Arc<AtomicUsize>,
    gate: watch::Receiver<bool>,
    first: Arc<AtomicUsize>,
    whole: Arc<AtomicUsize>,
}
async fn video(
    State(mut s): State<Origin>,
    Path(mode): Path<String>,
    method: axum::http::Method,
    h: HeaderMap,
) -> Response<Body> {
    if method != axum::http::Method::HEAD {
        s.calls.fetch_add(1, Ordering::SeqCst);
        if !h.contains_key(header::RANGE) {
            s.whole.fetch_add(1, Ordering::SeqCst);
        }
    }
    if mode == "landing" {
        return Response::builder()
            .header("Content-Type", "text/html")
            .body(Body::from("<html>sign in</html>"))
            .unwrap();
    }
    if matches!(mode.as_str(), "recover" | "truncated" | "swapped") {
        let response = Response::builder().header("Content-Type", "video/mp4");
        if method == axum::http::Method::HEAD {
            return response.status(405).body(Body::empty()).unwrap();
        }
        assert!(!h.contains_key(header::RANGE));
        let attempt = s.calls.load(Ordering::SeqCst);
        let size = s.body.len();
        let data = async_stream::stream! {
            if mode == "swapped" && attempt > 1 {
                yield Ok::<_, std::io::Error>(Bytes::from(vec![42; size]));
            } else if mode == "recover" && attempt == 3 {
                yield Ok(s.body);
            } else {
                // Send fewer bytes on the second attempt than were already
                // read by the player. Close before the declared Content-Length.
                let cut = if attempt == 1 { 130 * 1024 } else { 1024 };
                yield Ok(s.body.slice(..cut));
                let _ = s.gate.wait_for(|b| *b).await;
                sleep(Duration::from_millis(20)).await;
            }
        };
        return response
            .header(header::CONTENT_LENGTH, size)
            .body(Body::from_stream(data))
            .unwrap();
    }
    let response = Response::builder()
        .header("Content-Type", "video/mp4")
        .header("ETag", "\"build-1\"");
    if method == axum::http::Method::HEAD {
        if mode == "nohead" {
            return response.status(405).body(Body::empty()).unwrap();
        }
        let mut metadata = response.header("Content-Length", s.body.len());
        if mode != "full" && mode != "broken" {
            metadata = metadata.header(header::ACCEPT_RANGES, "bytes");
        }
        return metadata.body(Body::empty()).unwrap();
    }
    if mode == "broken" {
        return response.status(403).body(Body::empty()).unwrap();
    }
    if mode == "badwhole" {
        return response.body(Body::from("new version")).unwrap();
    }
    if matches!(mode.as_str(), "resized" | "larger") && !h.contains_key(header::RANGE) {
        let len = if mode == "larger" {
            s.body.len() + 8192
        } else {
            2 * BLOCK as usize + 100
        };
        return response.body(Body::from(vec![37; len])).unwrap();
    }
    let response = match mode.as_str() {
        "ignored" | "untagged" => Response::builder().header("Content-Type", "video/mp4"),
        "retagged" => Response::builder()
            .header("Content-Type", "video/mp4")
            .header("ETag", "\"build-2\""),
        _ => response,
    };
    if matches!(
        mode.as_str(),
        "full" | "nohead" | "ignored" | "ignoredretry"
    ) || (matches!(
        mode.as_str(),
        "untagged" | "retagged" | "lateuntagged" | "latecut" | "sparsecut" | "sparsetailcut"
    ) && !h.contains_key(header::RANGE))
    {
        let full = s.body;
        let size = full.len();
        let interrupted = mode == "ignoredretry" && h.contains_key(header::RANGE);
        let data = async_stream::stream! {
            yield Ok::<_,std::io::Error>(full.slice(..128*1024));
            let _=s.gate.wait_for(|b|*b).await;
            if !interrupted {
                yield Ok(full.slice(128*1024..));
            }
        };
        return response
            .status(200)
            .header("Content-Length", size)
            .body(Body::from_stream(data))
            .unwrap();
    }
    let raw = h[header::RANGE].to_str().unwrap();
    let (a, b) = raw.trim_start_matches("bytes=").split_once('-').unwrap();
    let (a, b) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
    if a == 0 && b > 0 {
        let prior = s.first.fetch_add(1, Ordering::SeqCst);
        if (mode == "short" && prior == 0)
            || (mode == "twice" && prior < 2)
            || mode == "alwaysshort"
        {
            return response
                .status(206)
                .header("Content-Range", format!("bytes {a}-{b}/{}", s.body.len()))
                .body(Body::from(s.body.slice(..1024)))
                .unwrap();
        }
    }
    let sparse = mode.starts_with("sparse");
    let available = (a == 0 && mode != "sparseonly")
        || (mode == "seek" && a >= 2 * BLOCK as usize)
        || if mode == "sparselast" {
            b + 1 == s.body.len()
        } else {
            sparse && a == 2 * BLOCK as usize
        };
    if !available {
        let _ = s.gate.wait_for(|b| *b).await;
    }
    if !available && matches!(mode.as_str(), "resized" | "larger") {
        // Confirm a different length with a fresh, unconditional request.
        return response.body(Body::from(vec![99; BLOCK as usize])).unwrap();
    }
    if a > 0 && mode == "lateuntagged" {
        return Response::builder()
            .status(206)
            .header("Content-Type", "video/mp4")
            .header("Content-Range", format!("bytes {a}-{b}/{}", s.body.len()))
            .body(Body::from(s.body.slice(a..=b)))
            .unwrap();
    }
    if !available
        && (sparse
            || matches!(
                mode.as_str(),
                "change" | "changehold" | "lateignored" | "latecut"
            ))
    {
        let size = s.body.len();
        let data = if mode == "change" {
            // Same length, different bytes in an already delivered block.
            Body::from(vec![42; size])
        } else if mode == "changehold" {
            Body::from_stream(async_stream::stream! {
                let _ = s.gate.wait_for(|b| !*b).await;
                yield Ok::<_, std::io::Error>(vec![42; size]);
            })
        } else if mode == "sparsechange" {
            let mut changed = s.body.to_vec();
            changed[2 * BLOCK as usize + 11] ^= 1;
            Body::from(changed)
        } else if mode == "sparseslow" {
            let split = BLOCK as usize + 8192;
            Body::from_stream(async_stream::stream! {
                yield Ok::<_, std::io::Error>(s.body.slice(..split));
                let _ = s.gate.wait_for(|b| !*b).await;
                yield Ok(s.body.slice(split..));
            })
        } else if matches!(mode.as_str(), "latecut" | "sparsecut" | "sparsetailcut") {
            let cut = match mode.as_str() {
                "sparsetailcut" => 3 * BLOCK as usize + 128 * 1024,
                "sparsecut" => 2 * BLOCK as usize,
                _ => 16 * 1024,
            };
            Body::from_stream(async_stream::stream! {
                yield Ok::<_, std::io::Error>(s.body.slice(..cut));
                sleep(Duration::from_millis(20)).await;
            })
        } else {
            Body::from(s.body)
        };
        return response
            .status(200)
            .header(header::CONTENT_LENGTH, size)
            .body(data)
            .unwrap();
    }
    // Measure bytes, including any unexpected metadata probe.
    // Counting requests alone confuses parallel ranges with duplicate downloads.
    s.range_bytes.fetch_add(b - a + 1, Ordering::SeqCst);
    response
        .status(206)
        .header("Content-Range", format!("bytes {a}-{b}/{}", s.body.len()))
        .body(Body::from(s.body.slice(a..=b)))
        .unwrap()
}
struct Setup {
    root: tempfile::TempDir,
    core: Arc<Core>,
    upstream: Origin,
    release: watch::Sender<bool>,
    url: String,
    client: Client,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Setup {
    fn drop(&mut self) {
        self.core.stop();
        self.server.abort()
    }
}
async fn setup() -> Result<Setup> {
    let root = tempfile::tempdir()?;
    let core = Core::open(Layout::at(root.path())?)?;
    core.listen(0).await?;
    core.start_workers(false);
    let (release, gate) = watch::channel(false);
    let body = Bytes::from(
        (0..(BLOCK as usize * 4 + 321))
            .map(|i| (i % 251) as u8)
            .collect::<Vec<_>>(),
    );
    let upstream = Origin {
        body,
        calls: Arc::default(),
        range_bytes: Arc::default(),
        gate,
        first: Arc::default(),
        whole: Arc::default(),
    };
    let routes = Router::new()
        .route("/{mode}", get(video))
        .with_state(upstream.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()?;
    Ok(Setup {
        root,
        core,
        upstream,
        release,
        url,
        client,
        server,
    })
}
async fn wait_status(core: &Core, id: &str, status: Status) -> Result<()> {
    timeout(Duration::from_secs(8), async {
        loop {
            {
                let m = core.item(id)?;
                if m.status == status && !m.busy {
                    return Ok(());
                }
                if m.status == Status::Failed && status != Status::Failed {
                    bail!("{}", m.error)
                }
            }
            sleep(Duration::from_millis(12)).await;
        }
    })
    .await?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn group_limits_control_live_range_requests_and_queued_downloads() -> Result<()> {
    let t = setup().await?;
    t.core.change_group(GroupChange {
        action: "move".into(),
        key: "pypy".into(),
        hosts: vec!["127.0.0.1".into()],
        ..Default::default()
    })?;
    let set_limits = |jobs, threads| {
        t.core.change_group(GroupChange {
            action: "download".into(),
            key: "pypy".into(),
            download: Some(DownloadLimits { jobs, threads }),
            ..Default::default()
        })
    };
    set_limits(1, 1)?;
    let first = t.core.add(&format!("{}/first", t.url), "", None)?;
    let wait_calls = async |count| {
        timeout(Duration::from_secs(5), async {
            while t.upstream.calls.load(Ordering::SeqCst) < count {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
    };
    // Block zero succeeds, then every subsequent range waits at the gate.
    wait_calls(2).await?;
    let second = t.core.add(&format!("{}/second", t.url), "", None)?;
    sleep(Duration::from_millis(100)).await;
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 2);
    assert_eq!(t.core.item(&second)?.status, Status::Queued);
    set_limits(1, 3)?;
    wait_calls(4).await?;
    assert_eq!(t.core.item(&second)?.status, Status::Queued);
    set_limits(2, 3)?;
    wait_calls(8).await?;
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 8);
    t.release.send(true)?;
    wait_status(&t.core, &first, Status::Complete).await?;
    wait_status(&t.core, &second, Status::Complete).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn mid_video_join_preempts_stalled_download_and_refills_the_gap() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let mut prefs = t.core.preferences();
    prefs.threads = 1;
    t.core.configure(prefs)?;
    let entry = "http://example.test/seek";
    let link = handoff(&t.core, entry).await?;
    let id = vrcue_core::model::Source::parse(entry, "")?.id;
    let header = t
        .client
        .get(&link)
        .header(header::RANGE, "bytes=0-4095")
        .send()
        .await?;
    assert_eq!(header.bytes().await?, t.upstream.body.slice(..4096));
    // The only slot is now blocked on block 1. Do not release the gate
    // until both blocks at the new playhead have reached the player.
    timeout(Duration::from_secs(3), async {
        while t.upstream.calls.load(Ordering::SeqCst) < 2 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let start = 2 * BLOCK as usize + 4096;
    let end = 3 * BLOCK as usize + 8192;
    let seek = t
        .client
        .get(&link)
        .header(header::RANGE, format!("bytes={start}-{}", end - 1))
        .send()
        .await?;
    assert_eq!(seek.status(), 206);
    assert_eq!(seek.bytes().await?, t.upstream.body.slice(start..end));
    assert_eq!(t.core.item(&id)?.status, Status::Downloading);
    t.release.send(true)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(
        t.client.get(&link).send().await?.bytes().await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 1);
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn repeated_short_ranges_warn_once_and_keep_terminal_errors_visible() -> Result<()> {
    use vrcue_core::logs::Filter;
    let t = setup().await?;
    t.release.send(true)?;
    let id = t.core.add(&format!("{}/twice", t.url), "Room song", None)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    let rows = |level: &str| {
        t.core.logs.page(&Filter {
            level: level.into(),
            ..Default::default()
        })
    };
    assert_eq!(rows("WARN").total, 1);
    assert_eq!(rows("ALERT").total, 0);
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 3);
    let link = t.core.session(&id, false)?;
    assert_eq!(
        t.client.get(link).send().await?.bytes().await?,
        t.upstream.body
    );
    let filter = Filter {
        q: "Room song".into(),
        ..Default::default()
    };
    let text = t.core.logs.selection(&filter, false)?.text;
    assert!(text.contains(&id[..8]));
    assert!(text.contains("Retries 2") || text.contains("重试 2 次"));
    for row in rows("")
        .rows
        .iter()
        .filter(|r| r.message.contains(&id[..8]))
    {
        assert!(row.message.contains("Room song"), "{}", row.message);
    }
    assert!(t.core.logs.page(&filter).total >= 7);
    let failed = t
        .core
        .add(&format!("{}/alwaysshort", t.url), "Bad clip", None)?;
    wait_status(&t.core, &failed, Status::Failed).await?;
    let alerts = rows("ALERT");
    assert_eq!(alerts.total, 2);
    assert!(alerts.rows.iter().all(|r| r.message.contains("Bad clip")));
    assert_eq!(alerts.rows[0].level, "ERROR");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn retry_alert_identifies_only_the_incomplete_video() -> Result<()> {
    let t = setup().await?;
    t.release.send(true)?;
    let id = t
        .core
        .add(&format!("{}/short", t.url), "Studio clip", None)?;
    let other = t.core.add(&format!("{}/full", t.url), "Other clip", None)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    wait_status(&t.core, &other, Status::Complete).await?;
    let rows = t
        .core
        .logs
        .page(&vrcue_core::logs::Filter {
            level: "WARN".into(),
            area: "download".into(),
            ..Default::default()
        })
        .rows;
    assert_eq!(rows.len(), 1);
    let warning = &rows[0].message;
    for part in ["Studio clip", "127.0.0.1", &id[..8], "1/5"] {
        assert!(warning.contains(part), "{warning}");
    }
    assert!(!warning.contains("Other clip"));
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn streaming_hit_ranges_and_physical_folders() -> Result<()> {
    let t = setup().await?;
    let c = &t.core;
    let url = format!("{}/ranged", t.url);
    let id = c.add(&url, "sample", None)?;
    let link = c.session(&id, false)?;
    let cold = t
        .client
        .get(&link)
        .header("Range", "bytes=0-16383")
        .send()
        .await?;
    assert_eq!(cold.status(), 206);
    assert_eq!(cold.bytes().await?, t.upstream.body.slice(..16384));
    assert_ne!(c.item(&id)?.status, Status::Complete);
    assert_eq!(c.add(&url, "", None)?, id);
    assert!(c.task(&id, "delete").is_err());
    let repeat = t
        .client
        .get(&link)
        .header("Range", "bytes=4-20")
        .send()
        .await?;
    assert_eq!(repeat.bytes().await?, t.upstream.body.slice(4..21));
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 1);
    t.release.send(true)?;
    wait_status(c, &id, Status::Complete).await?;
    let n = t.upstream.calls.load(Ordering::SeqCst);
    t.server.abort();
    assert_eq!(t.client.head(&link).send().await?.content_length(), Some(0));
    let tail = t
        .client
        .get(&link)
        .header("Range", "bytes=-21")
        .send()
        .await?;
    assert_eq!(
        tail.bytes().await?,
        t.upstream.body.slice(t.upstream.body.len() - 21..)
    );
    assert_eq!(
        t.client.get(&link).send().await?.bytes().await?,
        t.upstream.body
    );
    assert_eq!(
        t.client
            .get(&link)
            .header("Range", "bytes=99999999-")
            .send()
            .await?
            .status(),
        416
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), n);
    assert_eq!(
        c.folder("item", &id)?,
        t.root.path().join("Cache/Pending/Temporary")
    );
    let dest = c.change_group(GroupChange {
        action: "create".into(),
        hosts: vec!["127.0.0.1".into()],
        name: "测试来源".into(),
        policy: Some(0),
        ..Default::default()
    })?;
    assert_eq!(
        c.folder("item", &id)?,
        t.root
            .path()
            .join(format!("Cache/Group-{}/Temporary", dest.key))
    );
    c.set_policy(&id, 0)?;
    assert_eq!(
        c.folder("item", &id)?,
        t.root
            .path()
            .join(format!("Cache/Group-{}/Persistent", dest.key))
    );
    c.change_group(GroupChange {
        action: "undo".into(),
        ..Default::default()
    })?;
    assert_eq!(
        c.folder("item", &id)?,
        t.root.path().join("Cache/Pending/Persistent")
    );
    c.revoke(&link);
    assert_eq!(t.client.get(&link).send().await?.status(), 404);
    c.task(&id, "delete")?;
    assert!(c.library(Default::default()).total == 0);
    Ok(())
}

#[tokio::test]
async fn sequential_starts_before_eof() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/full", t.url), "full", None)?;
    let link = t.core.session(&id, true)?;
    let first = t
        .client
        .get(&link)
        .header("Range", "bytes=0-512")
        .send()
        .await?
        .bytes()
        .await?;
    assert_eq!(first, t.upstream.body.slice(..513));
    assert!(t.core.item(&id)?.saved < t.upstream.body.len() as u64);
    t.release.send(true)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(
        t.client.get(&link).send().await?.bytes().await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn sequential_retries_without_duplicating_bytes_for_active_readers() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/recover", t.url), "clip", None)?;
    let link = t.core.session(&id, true)?;
    let mut reading = t.client.get(&link).send().await?;
    let mut bytes = reading.chunk().await?.unwrap().to_vec();
    assert!(!bytes.is_empty());
    t.release.send(true)?;
    while let Some(chunk) = reading.chunk().await? {
        bytes.extend_from_slice(&chunk);
    }
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(bytes, t.upstream.body);
    assert_eq!(
        t.client.get(link).send().await?.bytes().await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 3);
    Ok(())
}

#[tokio::test]
async fn sequential_bounds_attempts_and_rejects_changed_prefix_or_access_denial() -> Result<()> {
    for (mode, count) in [("truncated", 3), ("swapped", 2), ("broken", 1)] {
        let t = setup().await?;
        t.release.send(true)?;
        let id = t.core.add(&format!("{}/{mode}", t.url), "clip", None)?;
        wait_status(&t.core, &id, Status::Failed).await?;
        assert_eq!(t.upstream.calls.load(Ordering::SeqCst), count, "{mode}");
        let error = t.core.item(&id)?.error;
        assert_eq!(
            error.contains(&vrcue_core::i18n::text::stream_failed(3)),
            count == 3,
            "{error}"
        );
        if mode == "swapped" {
            assert!(
                error.contains(vrcue_core::i18n::text::version_changed()),
                "{error}"
            );
        }
        assert!(!error.contains(&t.url));
    }
    Ok(())
}

#[tokio::test]
async fn ignored_range_streams_one_response_to_two_readers_before_eof() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/ignored", t.url), "clip", None)?;
    let link = t.core.session(&id, true)?;
    let read = |range| t.client.get(&link).header("Range", range).send();
    let (a, b) = tokio::join!(read("bytes=0-512"), read("bytes=128-1023"));
    assert_eq!(a?.bytes().await?, t.upstream.body.slice(..513));
    assert_eq!(b?.bytes().await?, t.upstream.body.slice(128..1024));
    let item = t.core.item(&id)?;
    assert!(!item.parallel && item.saved < item.size);
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    t.release.send(true)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(
        t.client.get(link).send().await?.bytes().await?,
        t.upstream.body
    );
    Ok(())
}

#[tokio::test]
async fn interrupted_range_fallback_replays_the_visible_prefix() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/ignoredretry", t.url), "", None)?;
    let link = t.core.session(&id, true)?;
    let mut reading = t.client.get(link).send().await?;
    let mut bytes = reading.chunk().await?.unwrap().to_vec();
    t.release.send(true)?;
    while let Some(chunk) = reading.chunk().await? {
        bytes.extend_from_slice(&chunk);
    }
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(bytes, t.upstream.body);
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn unverifiable_ranges_restart_once_without_splicing() -> Result<()> {
    for mode in ["untagged", "retagged"] {
        let t = setup().await?;
        t.release.send(true)?;
        let id = t.core.add(&format!("{}/{mode}", t.url), "clip", None)?;
        wait_status(&t.core, &id, Status::Complete).await?;
        assert!(!t.core.item(&id)?.parallel);
        assert!(t.upstream.range_bytes.load(Ordering::SeqCst) > 0);
        assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 1);
        let link = t.core.session(&id, false)?;
        assert_eq!(
            t.client.get(link).send().await?.bytes().await?,
            t.upstream.body
        );
    }
    Ok(())
}

#[tokio::test]
async fn ignored_range_still_checks_the_full_response_size() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/badwhole", t.url), "", None)?;
    wait_status(&t.core, &id, Status::Failed).await?;
    let item = t.core.item(&id)?;
    assert_eq!(item.saved, 0);
    assert!(
        item.error
            .contains(vrcue_core::i18n::text::video_size_changed())
    );
    Ok(())
}

#[tokio::test]
async fn range_fallback_replays_a_partial_download_for_an_active_player() -> Result<()> {
    for mode in ["lateignored", "lateuntagged", "latecut"] {
        let t = setup().await?;
        let id = t.core.add(&format!("{}/{mode}", t.url), "", None)?;
        let link = t.core.session(&id, true)?;
        let mut reading = t.client.get(&link).send().await?;
        let mut bytes = reading.chunk().await?.unwrap().to_vec();
        assert_eq!(t.core.item(&id)?.saved, BLOCK);
        assert!(t.core.item(&id)?.parallel);
        t.release.send(true)?;
        while let Some(chunk) = reading.chunk().await? {
            bytes.extend_from_slice(&chunk);
        }
        wait_status(&t.core, &id, Status::Complete).await?;
        assert!(!t.core.item(&id)?.parallel);
        assert_eq!(bytes, t.upstream.body);
        assert_eq!(
            t.upstream.whole.load(Ordering::SeqCst),
            usize::from(mode != "lateignored")
        );
    }
    Ok(())
}

#[tokio::test]
async fn sparse_fallback_publishes_gaps_before_reaching_later_blocks() -> Result<()> {
    for mode in ["sparseslow", "sparsecut", "sparsetailcut", "sparsechange"] {
        let t = setup().await?;
        let id = t.core.add(&format!("{}/{mode}", t.url), "clip", None)?;
        let link = t.core.session(&id, true)?;
        let offset = 2 * BLOCK as usize;
        let seek = t
            .client
            .get(&link)
            .header("Range", format!("bytes={offset}-{}", offset + 511))
            .send()
            .await?;
        assert_eq!(
            seek.bytes().await?,
            t.upstream.body.slice(offset..offset + 512)
        );
        let mut reader = t.client.get(&link).send().await?;
        let mut bytes = reader.chunk().await?.unwrap().to_vec();
        assert_eq!(t.core.item(&id)?.saved, 2 * BLOCK);
        let folder = t.core.folder("item", &id)?;
        t.release.send(true)?;
        if mode == "sparsechange" {
            wait_status(&t.core, &id, Status::Complete).await?;
            let mut changed = t.upstream.body.to_vec();
            changed[offset + 11] ^= 1;
            while let Some(chunk) = reader.chunk().await? {
                bytes.extend_from_slice(&chunk);
            }
            assert_eq!(bytes, changed);
            assert_eq!(t.client.get(&link).send().await?.bytes().await?, changed);
            assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
            assert!(!t.core.item(&id)?.parallel);
            // Finishing both responses releases the lease and allows relocation.
            let completed = t.core.folder("item", &id)?;
            assert_eq!(std::fs::read_dir(&completed)?.count(), 1);
            if completed != folder {
                assert_eq!(std::fs::read_dir(folder)?.count(), 0);
            }
        } else {
            if mode == "sparseslow" {
                // The origin is still withholding the next cached block.
                // The partial gap should be readable without a staging file.
                let gap = t
                    .client
                    .get(&link)
                    .header("Range", format!("bytes={BLOCK}-{}", BLOCK + 511))
                    .send()
                    .await?;
                assert_eq!(
                    gap.bytes().await?,
                    t.upstream.body.slice(BLOCK as usize..BLOCK as usize + 512)
                );
                let item = t.core.item(&id)?;
                assert!(item.saved > BLOCK && item.saved < 2 * BLOCK);
                assert!(!item.parallel);
                assert_eq!(std::fs::read_dir(&folder)?.count(), 1);
                t.release.send(false)?;
            }
            while let Some(chunk) = reader.chunk().await? {
                bytes.extend_from_slice(&chunk);
            }
            wait_status(&t.core, &id, Status::Complete).await?;
            assert_eq!(bytes, t.upstream.body);
            assert_eq!(
                t.upstream.whole.load(Ordering::SeqCst),
                usize::from(mode.ends_with("cut"))
            );
            assert!(!t.core.item(&id)?.parallel);
        }
    }
    Ok(())
}

#[tokio::test]
async fn sparse_fallback_does_not_count_a_seek_block_as_a_prefix() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/sparseonly", t.url), "", None)?;
    let link = t.core.session(&id, true)?;
    let offset = 2 * BLOCK as usize;
    let seek = t
        .client
        .get(&link)
        .header("Range", format!("bytes={offset}-{}", offset + 511))
        .send()
        .await?;
    assert_eq!(
        seek.bytes().await?,
        t.upstream.body.slice(offset..offset + 512)
    );
    assert_eq!(t.core.item(&id)?.saved, BLOCK);
    t.release.send(true)?;
    assert_eq!(
        t.client.get(link).send().await?.bytes().await?,
        t.upstream.body
    );
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn resumed_first_and_short_final_blocks_survive_range_fallback() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/sparselast", t.url), "clip", None)?;
    let tail = t.upstream.body.len() as u64 % BLOCK;
    timeout(Duration::from_secs(5), async {
        while t.core.item(&id).unwrap().saved != BLOCK + tail {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    t.core.task(&id, "pause")?;
    wait_status(&t.core, &id, Status::Paused).await?;
    t.core.stop();
    let resumed = Core::open(Layout::at(t.root.path())?)?;
    resumed.listen(0).await?;
    resumed.start_workers(false);
    t.release.send(true)?;
    resumed.task(&id, "resume")?;
    wait_status(&resumed, &id, Status::Complete).await?;
    assert_eq!(
        t.upstream.range_bytes.load(Ordering::SeqCst) as u64,
        BLOCK + tail
    );
    assert_eq!(
        t.client
            .get(resumed.session(&id, false)?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    resumed.stop();
    Ok(())
}

#[tokio::test]
async fn changed_version_replaces_cache_without_mixing_active_response() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/change", t.url), "", None)?;
    let link = t.core.session(&id, false)?;
    let mut old = t.client.get(&link).send().await?;
    let tag = old.headers()[header::ETAG].clone();
    let mut bytes = old.chunk().await?.unwrap().to_vec();
    assert_eq!(t.core.item(&id)?.saved, BLOCK);
    t.release.send(true)?;
    wait_status(&t.core, &id, Status::Complete).await?;
    while let Ok(Some(chunk)) = old.chunk().await {
        bytes.extend_from_slice(&chunk);
    }
    assert!(bytes.len() <= BLOCK as usize);
    assert_eq!(bytes, t.upstream.body[..bytes.len()]);
    // A client that retries its old offset conditionally must get the full
    // replacement, even if the new version has exactly the same length.
    let restart = t
        .client
        .get(&link)
        .header(header::RANGE, format!("bytes={}-", bytes.len()))
        .header(header::IF_RANGE, tag.clone())
        .send()
        .await?;
    assert_eq!(restart.status(), 200);
    let current = restart.headers()[header::ETAG].clone();
    assert_ne!(tag, current);
    assert_eq!(restart.bytes().await?, vec![42; t.upstream.body.len()]);
    let seek = t
        .client
        .get(link)
        .header(header::RANGE, "bytes=8-23")
        .header(header::IF_RANGE, current)
        .send()
        .await?;
    assert_eq!(seek.status(), 206);
    assert_eq!(seek.bytes().await?, vec![42; 16]);
    assert_eq!(t.core.item(&id)?.playback_revision, 1);
    assert!(!t.core.item(&id)?.parallel);
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn resized_fallback_confirms_length_and_reuses_playback_url() -> Result<()> {
    for mode in ["resized", "larger"] {
        let t = setup().await?;
        let id = t.core.add(&format!("{}/{mode}", t.url), "", None)?;
        let link = t.core.session(&id, true)?;
        let first = t
            .client
            .get(&link)
            .header("Range", "bytes=0-511")
            .send()
            .await?;
        assert_eq!(first.bytes().await?, t.upstream.body.slice(..512));
        t.release.send(true)?;
        wait_status(&t.core, &id, Status::Complete).await?;
        let item = t.core.item(&id)?;
        let expected = if mode == "larger" {
            t.upstream.body.len() as u64 + 8192
        } else {
            2 * BLOCK + 100
        };
        assert_eq!(item.size, expected);
        assert_eq!(item.saved, item.size);
        assert_eq!(
            t.client.get(link).send().await?.bytes().await?,
            vec![37; item.size as usize]
        );
        assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 1);
    }
    Ok(())
}

#[tokio::test]
async fn pause_and_resume_after_reopen() -> Result<()> {
    let t = setup().await?;
    let id = t.core.add(&format!("{}/ranged", t.url), "", None)?;
    timeout(Duration::from_secs(5), async {
        while t.core.item(&id).unwrap().saved == 0 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    t.core.task(&id, "pause")?;
    wait_status(&t.core, &id, Status::Paused).await?;
    t.core.stop();
    let resumed = Core::open(Layout::at(t.root.path())?)?;
    resumed.listen(0).await?;
    resumed.start_workers(false);
    t.release.send(true)?;
    resumed.task(&id, "resume")?;
    wait_status(&resumed, &id, Status::Complete).await?;
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 1);
    assert_eq!(
        t.client
            .get(resumed.session(&id, false)?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    resumed.stop();
    Ok(())
}

#[tokio::test]
async fn no_open_proxy_no_pending_preload_and_no_arbitrary_paths() -> Result<()> {
    let t = setup().await?;
    let base = format!("http://127.0.0.1:{}", t.core.listen_port());
    for path in [
        "/",
        "/settings",
        "/media/invalid/video.mp4",
        "/api?url=https://example.com",
        "/logs",
    ] {
        assert_eq!(
            t.client.get(format!("{base}{path}")).send().await?.status(),
            404
        );
    }
    t.core
        .observe_url("https://new.example.com/video.mp4?key=private")?;
    assert!(t.core.library(Default::default()).total == 0);
    assert_eq!(
        t.core
            .sources()
            .domains
            .iter()
            .find(|d| d.info.host == "new.example.com")
            .unwrap()
            .info
            .seen,
        1
    );
    assert!(
        !t.core
            .logs
            .selection(&Default::default(), false)?
            .text
            .contains("private")
    );
    Ok(())
}

fn request(raw: &str) -> Request {
    Request {
        input: raw.into(),
        access: Access::default(),
        resolved: None,
        login_required: false,
    }
}
async fn handoff(c: &Arc<Core>, entry: &str) -> Result<String> {
    match c.prepare_vrchat(request(entry)).await {
        Reply::Local(link) if local_link(&link) => Ok(link),
        other => bail!("unexpected handoff: {other:?}"),
    }
}
fn use_mock_proxy(t: &Setup) -> Result<()> {
    let mut p = t.core.preferences();
    p.proxy = "manual".into();
    p.port = url::Url::parse(&t.url)?.port().unwrap();
    p.media_port = t.core.listen_port();
    t.core.configure(p)?;
    Ok(())
}
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn player_joining_during_fallback_waits_for_the_verified_header() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let entry = "http://example.test/changehold";
    let id = vrcue_core::model::Source::parse(entry, "")?.id;
    let (a, b) = tokio::try_join!(handoff(&t.core, entry), handoff(&t.core, entry))?;
    let old = t
        .client
        .get(&a)
        .header(header::RANGE, "bytes=0-511")
        .send()
        .await?;
    assert_eq!(old.bytes().await?, t.upstream.body.slice(..512));
    t.release.send(true)?;
    timeout(Duration::from_secs(5), async {
        while t.core.item(&id).unwrap().parallel {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    let joined = t.client.get(&b).header(header::RANGE, "bytes=0-511").send();
    tokio::pin!(joined);
    assert!(
        timeout(Duration::from_millis(100), &mut joined)
            .await
            .is_err()
    );
    assert!(t.core.item(&id)?.active);
    t.release.send(false)?;
    let new = joined.await?;
    assert_eq!(new.status(), 206);
    assert_eq!(new.bytes().await?, vec![42; 512]);
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn waiting_vrchat_requests_recalculate_ranges_before_sending_headers() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let entry = "http://example.test/resized";
    let id = vrcue_core::model::Source::parse(entry, "")?.id;
    let (a, b) = tokio::try_join!(handoff(&t.core, entry), handoff(&t.core, entry))?;
    let first = t
        .client
        .get(&a)
        .header(header::RANGE, "bytes=0-511")
        .send()
        .await?;
    let old = first.headers()[header::ETAG].clone();
    assert_eq!(first.bytes().await?, t.upstream.body.slice(..512));
    let suffix = t.client.get(&a).header(header::RANGE, "bytes=-512").send();
    let resume = t
        .client
        .get(&b)
        .header(header::RANGE, format!("bytes={BLOCK}-"))
        .header(header::IF_RANGE, old.clone())
        .send();
    tokio::pin!(suffix, resume);
    tokio::select! {
        _ = &mut suffix => bail!("suffix headers committed while waiting for bytes"),
        _ = &mut resume => bail!("resume headers committed while waiting for bytes"),
        _ = sleep(Duration::from_millis(100)) => (),
    }
    assert!(t.core.item(&id)?.active);
    t.release.send(true)?;
    let (suffix, resume) = tokio::try_join!(suffix, resume)?;
    let size = 2 * BLOCK + 100;
    assert_eq!(suffix.status(), 206);
    assert_eq!(
        suffix.headers()[header::CONTENT_RANGE],
        format!("bytes {}-{}/{size}", size - 512, size - 1)
    );
    assert_ne!(suffix.headers()[header::ETAG], old);
    assert_eq!(
        suffix.headers()[header::ETAG],
        resume.headers()[header::ETAG]
    );
    assert_eq!(suffix.bytes().await?, vec![37; 512]);
    assert_eq!(resume.status(), 200);
    assert_eq!(resume.bytes().await?, vec![37; size as usize]);
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 1);
    assert_eq!(t.core.snapshot()?.vrchat, 3);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_vrchat_streams_survive_changed_seek_block_without_reconnecting() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let entry = "http://example.test/sparsechange";
    let id = vrcue_core::model::Source::parse(entry, "")?.id;
    let (a, b) = tokio::try_join!(handoff(&t.core, entry), handoff(&t.core, entry))?;
    let offset = 2 * BLOCK as usize;
    let seek = t
        .client
        .get(&a)
        .header(header::RANGE, format!("bytes={offset}-{}", offset + 511))
        .send()
        .await?;
    assert_eq!(
        seek.bytes().await?,
        t.upstream.body.slice(offset..offset + 512)
    );
    let (mut full, mut partial) = tokio::try_join!(
        t.client.get(&a).send(),
        t.client.get(&b).header(header::RANGE, "bytes=8192-").send()
    )?;
    assert_eq!(full.status(), 200);
    assert_eq!(partial.status(), 206);
    let mut x = full.chunk().await?.unwrap().to_vec();
    let mut y = partial.chunk().await?.unwrap().to_vec();
    t.release.send(true)?;
    let (a_tail, b_tail) = tokio::try_join!(full.bytes(), partial.bytes())?;
    x.extend_from_slice(&a_tail);
    y.extend_from_slice(&b_tail);
    let mut expected = t.upstream.body.to_vec();
    expected[offset + 11] ^= 1;
    assert_eq!(x, expected);
    assert_eq!(y, expected[8192..]);
    wait_status(&t.core, &id, Status::Complete).await?;
    assert_eq!(t.core.item(&id)?.playback_revision, 1);
    assert_eq!(t.core.snapshot()?.vrchat, 3);
    assert_eq!(t.upstream.whole.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn authenticated_handoff_works_with_queue_off_and_origin_offline() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let mut prefs = c.preferences();
    prefs.preload = false;
    c.configure(prefs)?;
    let local = format!("http://127.0.0.1:{}", c.listen_port());
    let unexpected = Client::builder()
        .no_proxy()
        .proxy(reqwest::Proxy::http(&local)?)
        .timeout(Duration::from_secs(8))
        .build()?;
    let entry = "http://api.pypy.dance/video?id=1234";
    assert_eq!(unexpected.get(entry).send().await?.status(), 404);
    c.observe_url(entry)?;
    c.pause_background(true);
    assert_eq!(c.library(Default::default()).total, 0);
    let link = handoff(c, entry).await?;
    assert_eq!(t.client.head(&link).send().await?.status(), 200);
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 0);
    assert_eq!(c.library(Default::default()).total, 0);
    let response = t
        .client
        .get(&link)
        .header("Range", "bytes=0-4095")
        .send()
        .await?;
    assert_eq!(response.status(), 206);
    assert_eq!(response.bytes().await?, t.upstream.body.slice(..4096));
    let video = &c.library(Default::default()).items[0];
    assert_eq!(video.group, "pypy");
    assert_ne!(video.status, Status::Complete);
    t.release.send(true)?;
    wait_status(c, &video.id, Status::Complete).await?;
    assert_eq!(
        c.folder("item", &video.id)?,
        t.root.path().join("Cache/PyPyDance/Persistent")
    );
    t.server.abort();
    let n = t.upstream.calls.load(Ordering::SeqCst);
    assert_eq!(
        t.client
            .get(handoff(c, entry).await?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), n);
    assert!(c.snapshot()?.vrchat >= 2);
    assert_eq!(c.snapshot()?.players, 0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn handoff_and_overlapping_players_share_one_origin_copy() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let entry = "http://api.pypy.dance/video?id=1234";
    let id = vrcue_core::model::Source::parse(entry, "")?.id;
    let player = &t.client;
    c.observe_url(entry)?;
    c.observe_url(entry)?;
    assert_eq!(c.library(Default::default()).total, 0);
    let (a, b) = tokio::try_join!(handoff(c, entry), handoff(c, entry))?;
    assert_ne!(a, b);
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 0);
    let (a, b) = tokio::try_join!(
        player.get(a).header("Range", "bytes=0-65535").send(),
        player.get(b).header("Range", "bytes=4096-131071").send(),
    )?;
    let preview = c.session(&id, true)?;
    let d = t
        .client
        .get(&preview)
        .header("Range", "bytes=0-4095")
        .send()
        .await?;
    assert_eq!(a.bytes().await?, t.upstream.body.slice(..65536));
    assert_eq!(b.bytes().await?, t.upstream.body.slice(4096..131072));
    assert_eq!(d.bytes().await?, t.upstream.body.slice(..4096));
    assert_ne!(c.item(&id)?.status, Status::Complete);
    t.release.send(true)?;
    wait_status(c, &id, Status::Complete).await?;
    let sent = || t.upstream.range_bytes.load(Ordering::SeqCst);
    let size = t.upstream.body.len();
    let first = sent();
    assert_eq!(size, first);
    assert_eq!(t.upstream.first.load(Ordering::SeqCst), 1);
    let calls = t.upstream.calls.load(Ordering::SeqCst);
    assert_eq!(
        player
            .get(handoff(c, entry).await?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), calls);
    assert_eq!(sent(), first);
    // Control: a player that goes straight to the same mock origin, bypassing
    // the local cache, pays for another full copy even if it is already cached.
    let direct = t
        .client
        .get(format!("{}/video", t.url))
        .header("Range", format!("bytes=0-{}", size - 1))
        .send()
        .await?;
    assert_eq!(direct.bytes().await?, t.upstream.body);
    assert_eq!(sent() - first, size);
    println!(
        "media={size} shared={first} replay=0 with_direct_bypass={}",
        sent()
    );
    Ok(())
}

#[tokio::test]
async fn portable_relocation_uses_only_relative_default_paths() -> Result<()> {
    let t = setup().await?;
    t.release.send(true)?;
    let id = t
        .core
        .add(&format!("{}/ranged", t.url), "relocate", Some(0))?;
    wait_status(&t.core, &id, Status::Complete).await?;
    let media = t.core.item(&id)?;
    let destination = tempfile::tempdir()?;
    let root = destination.path().join("测试 便携 VRCue");
    let new_layout = Layout::at(&root)?;
    t.core.stop();
    t.server.abort();
    let source = rusqlite::Connection::open(t.root.path().join("Data/VRCue.sqlite3"))?;
    source.execute(
        "VACUUM INTO ?1",
        [new_layout.data.join("VRCue.sqlite3").to_str().unwrap()],
    )?;
    std::fs::create_dir_all(root.join("Cache/Pending/Persistent"))?;
    std::fs::copy(
        t.root.path().join("Cache").join(&media.relative),
        root.join("Cache").join(&media.relative),
    )?;
    let moved = Core::open(new_layout)?;
    moved.listen(0).await?;
    assert_eq!(
        moved.folder("item", &id)?,
        root.join("Cache/Pending/Persistent")
    );
    assert_eq!(
        t.client
            .get(moved.session(&id, false)?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    assert!(
        moved
            .logs
            .export(&moved.paths.exports, &Default::default(), false)?
            .path
            .starts_with(root.join("Exports"))
    );
    moved.stop();
    Ok(())
}

#[tokio::test]
async fn first_download_preserves_untracked_partial_file() -> Result<()> {
    let t = setup().await?;
    let entry = format!("{}/ranged", t.url);
    let input = vrcue_core::model::Source::parse(&entry, "")?;
    let part = t
        .root
        .path()
        .join(format!("Cache/Pending/Incomplete/video_{}.part", input.id));
    std::fs::write(&part, b"do not replace")?;
    let id = t.core.add(&entry, "", None)?;
    wait_status(&t.core, &id, Status::Failed).await?;
    t.core.task(&id, "delete")?;
    assert_eq!(std::fs::read(&part)?, b"do not replace");
    Ok(())
}

#[tokio::test]
async fn labels_and_queue_logs_never_start_a_download() -> Result<()> {
    let t = setup().await?;
    let c = &t.core;
    let mut prefs = c.preferences();
    prefs.proxy = "manual".into();
    prefs.port = url::Url::parse(&t.url)?.port().unwrap();
    prefs.media_port = c.listen_port();
    c.configure(prefs)?;
    let link = "http://resolver.example.test/ranged?song=99";
    c.observe_url(link)?;
    assert_eq!(c.snapshot()?.pending, 1);
    assert_eq!(c.library(Default::default()).total, 0);
    let group = c.change_group(GroupChange {
        action: "create".into(),
        hosts: vec!["resolver.example.test".into()],
        name: "测试解析源".into(),
        policy: Some(12),
        ..Default::default()
    })?;
    t.release.send(true)?;
    c.observe_url(link)?;
    assert_eq!(c.library(Default::default()).total, 0);
    let id = vrcue_core::model::Source::parse(link, "")?.id;
    assert_eq!(
        t.client
            .get(handoff(c, link).await?)
            .send()
            .await?
            .bytes()
            .await?,
        t.upstream.body
    );
    wait_status(c, &id, Status::Complete).await?;
    assert_eq!(c.item(&id)?.policy, 12);
    assert_eq!(
        c.folder("item", &id)?,
        c.folder("group", &group.key)?.join("Temporary")
    );
    let html = "http://resolver.example.test/landing";
    c.observe_url(html)?;
    assert!(matches!(
        c.prepare_vrchat(request(html)).await,
        Reply::Extract { .. }
    ));
    assert_eq!(c.library(Default::default()).total, 1);
    Ok(())
}

#[tokio::test]
async fn first_seen_domains_and_external_extraction_share_the_same_cache() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    t.release.send(true)?;
    let c = &t.core;
    for (url, group) in [
        ("http://unlabelled.example.net/stream?id=1", "pending"),
        ("http://api.udon.dance/video?id=2", "wanna"),
        ("https://youtu.be/aqz-KE-bpKQ", "yt"),
        ("http://bili.example.net/landing", "pending"),
    ] {
        let mut req = request(url);
        if url.contains("youtu") || url.contains("landing") {
            assert!(matches!(
                c.prepare_vrchat(request(url)).await,
                Reply::Extract { .. }
            ));
            req.resolved = Some("http://cdn.example.net/ranged?sig=private".into());
        }
        let Reply::Local(link) = c.prepare_vrchat(req).await else {
            bail!("Missing handoff")
        };
        let id = vrcue_core::model::Source::parse(url, "")?.id;
        assert_eq!(
            t.client.get(link).send().await?.bytes().await?,
            t.upstream.body
        );
        wait_status(c, &id, Status::Complete).await?;
        assert_eq!(c.item(&id)?.group, group);
        if group == "pending" {
            assert_eq!(c.item(&id)?.policy, 24);
        }
        let before = t.upstream.calls.load(Ordering::SeqCst);
        let hot = if url.contains("youtu") {
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
        } else {
            url
        };
        assert_eq!(
            t.client
                .get(handoff(c, hot).await?)
                .send()
                .await?
                .bytes()
                .await?,
            t.upstream.body
        );
        assert_eq!(t.upstream.calls.load(Ordering::SeqCst), before);
    }
    assert!(
        !c.logs
            .selection(&Default::default(), false)?
            .text
            .contains("sig=private")
    );
    Ok(())
}

#[tokio::test]
async fn signed_extraction_uses_the_same_proxy_and_video_key_as_the_downloader() -> Result<()> {
    use vrcue_bridge::protocol::ExtractionRoute;
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let entry = "https://youtu.be/aqz-KE-bpKQ";
    let Reply::Extract { id, route } = c.prepare_vrchat(request(entry)).await else {
        bail!("missing extraction")
    };
    assert_eq!(
        route,
        ExtractionRoute::Proxy(format!("http://127.0.0.1:{}", c.preferences().port))
    );
    let mut p = c.preferences();
    p.proxy = "direct".into();
    c.configure(p)?;
    let Reply::Extract { id: other, route } = c
        .prepare_vrchat(request("https://www.youtube.com/watch?v=aqz-KE-bpKQ"))
        .await
    else {
        bail!("missing extraction")
    };
    assert_eq!(other, id);
    assert_eq!(route, ExtractionRoute::Direct);
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn restricted_local_session_binds_its_authority_and_approved_input() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let mut req = request("http://api.pypy.dance/video?id=42");
    req.access = Access {
        restricted: true,
        explicit: vec!["localhost".into()],
        suffix: vec![],
    };
    assert!(matches!(c.prepare_vrchat(req).await, Reply::Original));
    let mut req = request("http://api.pypy.dance/video?id=42");
    req.access = Access {
        restricted: true,
        explicit: vec!["localhost".into(), "api.pypy.dance".into()],
        suffix: vec![],
    };
    let Reply::Local(u) = c.prepare_vrchat(req).await else {
        panic!("expected a local session")
    };
    let host = format!("localhost:{}", c.listen_port());
    assert!(u.starts_with(&format!("http://{host}/media/")));
    let url = u.replace("localhost", "127.0.0.1");
    assert_eq!(t.client.head(&url).send().await?.status(), 404);
    assert_eq!(
        t.client
            .head(&url)
            .header("host", &host)
            .header("cookie", "test=1")
            .send()
            .await?
            .status(),
        404
    );
    assert_eq!(
        t.client
            .head(&url)
            .header("host", &host)
            .send()
            .await?
            .status(),
        200
    );
    Ok(())
}
#[tokio::test]
async fn restricted_routes_and_private_targets_return_original_without_prefetch() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let mut req = request("http://api.pypy.dance/video?id=42");
    req.access = Access {
        restricted: true,
        explicit: vec!["api.pypy.dance".into()],
        suffix: vec![],
    };
    assert!(matches!(c.prepare_vrchat(req).await, Reply::Original));
    for url in [
        "http://localhost/test",
        "http://127.0.0.1/ranged",
        "http://192.168.0.1/stream",
        "file:///c:/foo",
    ] {
        assert!(matches!(
            c.prepare_vrchat(request(url)).await,
            Reply::Original
        ));
    }
    assert_eq!(c.library(Default::default()).total, 0);
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn missing_head_reuses_the_first_get() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let c = &t.core;
    let url = "http://example.test/nohead";
    let link = handoff(c, url).await?;
    let link2 = handoff(c, url).await?;
    let prefix = t
        .client
        .get(link)
        .header("Range", "bytes=0-2047")
        .send()
        .await?
        .bytes()
        .await?;
    assert_eq!(prefix, t.upstream.body.slice(..2048));
    t.release.send(true)?;
    assert_eq!(
        t.client.get(link2).send().await?.bytes().await?,
        t.upstream.body
    );
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn failed_first_get_returns_original_without_a_background_transfer() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let raw = "http://example.test/broken";
    let link = handoff(&t.core, raw).await?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()?;
    let res = client.get(&link).send().await?;
    assert_eq!(res.status(), 307);
    assert_eq!(res.headers()[header::LOCATION], raw);
    assert_eq!(t.upstream.range_bytes.load(Ordering::SeqCst), 0);
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 1);
    let id = vrcue_core::model::Source::parse(raw, "")?.id;
    assert_eq!(t.core.item(&id)?.status, Status::Failed);
    Ok(())
}

#[tokio::test]
async fn record_only_prevents_probe_and_handoff_even_with_cached_metadata() -> Result<()> {
    let t = setup().await?;
    use_mock_proxy(&t)?;
    let raw = "http://example.test/nohead";
    t.core.observe_url(raw)?;
    t.core.change_group(GroupChange {
        action: "domainPolicy".into(),
        hosts: vec!["example.test".into()],
        policy: Some(-1),
        ..Default::default()
    })?;
    assert!(matches!(
        t.core.prepare_vrchat(request(raw)).await,
        Reply::Original
    ));
    assert_eq!(t.upstream.calls.load(Ordering::SeqCst), 0);
    assert_eq!(t.core.library(Default::default()).total, 0);
    Ok(())
}
