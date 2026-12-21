//! Synthetic origins, entirely offline. Manifest and part requests use the same
//! configured HTTP proxy as ordinary media. No game or external service needed.
use anyhow::{Result, bail};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Response, Uri, header},
};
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
    model::{Source, Status},
    paths::Layout,
};
#[derive(Clone)]
struct Mock {
    sent: Arc<AtomicUsize>,
    first: Arc<AtomicUsize>,
    second: Arc<AtomicUsize>,
    gate: watch::Receiver<bool>,
}
async fn serve(
    State(mut state): State<Mock>,
    url: Uri,
    method: axum::http::Method,
    headers: HeaderMap,
) -> Response<Body> {
    let doc = match url.path() {
        "/master.m3u8" => Some(
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=200\nskip.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=400\nvod.m3u8\n",
        ),
        "/vod.m3u8" => Some(
            "#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:4.5,\na.ts?sig=not-for-player\n#EXTINF:3,\nb.ts\n#EXTINF:4.5,\na.ts?sig=not-for-player\n#EXT-X-ENDLIST\n",
        ),
        "/changes.m3u8" => Some(
            "#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXTINF:4.5,\nmutable.ts\n#EXTINF:3,\nb.ts\n#EXT-X-ENDLIST\n",
        ),
        "/retry.m3u8" => Some(
            "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3,\na.ts\n#EXTINF:3,\nshort.ts\n#EXT-X-ENDLIST\n",
        ),
        "/retry.mpd" => Some(
            r#"<MPD type="static" mediaPresentationDuration="PT6S"><Period>
            <AdaptationSet mimeType="video/mp4"><Representation id="v" bandwidth="1000">
            <SegmentList timescale="1" duration="3"><SegmentURL media="first.mp4"/><SegmentURL media="short.m4s"/></SegmentList>
            </Representation></AdaptationSet></Period></MPD>"#,
        ),
        "/range.m3u8" => Some(
            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"all.mp4\",BYTERANGE=\"4@0\"\n#EXTINF:1,\n#EXT-X-BYTERANGE:4@4\nall.mp4\n#EXTINF:1,\n#EXT-X-BYTERANGE:4\nall.mp4\n#EXT-X-ENDLIST\n",
        ),
        "/live.m3u8" => Some("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\ncurrent.ts\n"),
        "/key.m3u8" => Some(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"secret\"\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\na.ts\n#EXT-X-ENDLIST\n",
        ),
        "/protected.mpd" => Some(
            r#"<MPD mediaPresentationDuration="PT5S"><Period><AdaptationSet><ContentProtection/></AdaptationSet></Period></MPD>"#,
        ),
        "/stream.mpd" => Some(
            r#"<MPD type="static" mediaPresentationDuration="PT6S" xmlns="urn:mpeg:dash:schema:mpd:2011"><Period>
        <AdaptationSet mimeType="video/mp4" codecs="avc1.42C01F"><SegmentTemplate timescale="1" media="$RepresentationID$-$Number%02d$.m4s?sig=not-for-player" initialization="first.mp4"><SegmentTimeline><S t="0" d="3" r="-1"/></SegmentTimeline></SegmentTemplate>
        <Representation id="v" bandwidth="1000" width="640" height="360"/></AdaptationSet>
        <AdaptationSet mimeType="audio/mp4"><Representation id="a" bandwidth="128"><SegmentList timescale="1" duration="3"><SegmentURL media="a1.m4a"/><SegmentURL media="a2.m4a"/></SegmentList></Representation></AdaptationSet>
        </Period></MPD>"#,
        ),
        _ => None,
    };
    if let Some(text) = doc {
        return Response::builder()
            .header(
                header::CONTENT_TYPE,
                if url.path().ends_with(".mpd") {
                    "application/dash+xml"
                } else {
                    "application/vnd.apple.mpegurl"
                },
            )
            .body(Body::from(text))
            .unwrap();
    }
    let changed = url.path() == "/mutable.ts" && *state.gate.borrow();
    let body = match url.path() {
        "/short.ts" | "/short.m4s" => {
            let attempt = state.second.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt < 3 || !*state.gate.borrow() {
                let partial = async_stream::stream! {
                    yield Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"xx"));
                    sleep(Duration::from_millis(20)).await;
                };
                return Response::builder()
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .header(header::CONTENT_LENGTH, 4)
                    .body(Body::from_stream(partial))
                    .unwrap();
            }
            "EFGH"
        }
        "/mutable.ts" if changed => "WXYZ",
        "/mutable.ts" => "ABCD",
        "/a.ts" => "ABCD",
        "/b.ts" => {
            state.second.fetch_add(1, Ordering::SeqCst);
            let _ = state.gate.wait_for(|b| *b).await;
            "EFGH"
        }
        "/all.mp4" => "abcdefghijkl",
        "/first.mp4" => {
            state.first.fetch_add(1, Ordering::SeqCst);
            "init"
        }
        "/v-01.m4s" => "v001",
        "/v-02.m4s" => "v002",
        "/a1.m4a" => "aud1",
        "/a2.m4a" => "aud2",
        _ => return Response::builder().status(404).body(Body::empty()).unwrap(),
    };
    let mut res = Response::builder().header(header::CONTENT_TYPE, "application/octet-stream");
    if matches!(url.path(), "/a.ts" | "/mutable.ts") {
        res = res.header(header::ETAG, if changed { "\"v2\"" } else { "\"v1\"" });
        if method == axum::http::Method::HEAD {
            return res
                .header(header::CONTENT_LENGTH, body.len())
                .body(Body::empty())
                .unwrap();
        }
        state.first.fetch_add(1, Ordering::SeqCst);
    }
    let bytes = if let Some(spec) = headers.get(header::RANGE) {
        let (a, b) = spec.to_str().unwrap()[6..].split_once('-').unwrap();
        let (a, b) = (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap());
        res = res.status(206).header(
            header::CONTENT_RANGE,
            format!("bytes {a}-{b}/{}", body.len()),
        );
        &body[a..=b]
    } else {
        body
    };
    state.sent.fetch_add(bytes.len(), Ordering::SeqCst);
    res.body(Body::from(bytes)).unwrap()
}
struct Setup {
    root: tempfile::TempDir,
    core: Arc<Core>,
    sent: Arc<AtomicUsize>,
    first: Arc<AtomicUsize>,
    second: Arc<AtomicUsize>,
    release: watch::Sender<bool>,
    server: tokio::task::JoinHandle<()>,
    client: Client,
}
impl Drop for Setup {
    fn drop(&mut self) {
        self.server.abort();
        self.core.stop();
    }
}
fn request(url: &str) -> Request {
    Request {
        input: url.into(),
        access: Access::default(),
        resolved: None,
        login_required: false,
    }
}
async fn link(c: &Arc<Core>, url: &str) -> Result<url::Url> {
    let Reply::Local(u) = c.prepare_vrchat(request(url)).await else {
        bail!("manifest was declined")
    };
    assert!(local_link(&u));
    Ok(url::Url::parse(&u)?)
}
async fn setup() -> Result<Setup> {
    let root = tempfile::tempdir()?;
    let core = Core::open(Layout::at(root.path())?)?;
    core.listen(0).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut p = core.preferences();
    p.proxy = "manual".into();
    p.port = listener.local_addr()?.port();
    p.media_port = core.listen_port();
    core.configure(p)?;
    core.start_workers(false);
    let (release, gate) = watch::channel(false);
    let sent = Arc::new(AtomicUsize::new(0));
    let first = Arc::new(AtomicUsize::new(0));
    let second = Arc::new(AtomicUsize::new(0));
    let router = Router::new().fallback(serve).with_state(Mock {
        gate,
        sent: sent.clone(),
        first: first.clone(),
        second: second.clone(),
    });
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Ok(Setup {
        root,
        core,
        sent,
        first,
        second,
        release,
        server,
        client: Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()?,
    })
}
async fn wait(c: &Core, raw: &str) -> Result<()> {
    let id = Source::parse(raw, "")?.id;
    timeout(Duration::from_secs(6), async {
        loop {
            let m = c.item(&id)?;
            if m.status == Status::Failed {
                bail!("{}", m.error)
            }
            if m.status == Status::Complete && !m.busy {
                break;
            }
            sleep(Duration::from_millis(15)).await;
        }
        Ok::<(), anyhow::Error>(())
    })
    .await??;
    Ok(())
}
#[tokio::test]
async fn hls_shares_segments_and_replays_after_database_reopen() -> Result<()> {
    let t = setup().await?;
    let raw = "http://unknown.example.test/master.m3u8";
    let u = link(&t.core, raw).await?;
    let master = t.client.get(u.clone()).send().await?.text().await?;
    assert!(master.contains("main.m3u8") && !master.contains("skip"));
    let media = t
        .client
        .get(u.join("main.m3u8")?)
        .send()
        .await?
        .text()
        .await?;
    assert!(!media.contains("sig") && media.matches("part-0.ts").count() == 2);
    assert_eq!(t.sent.load(Ordering::SeqCst), 0);
    let part = u.join("part-0.ts")?;
    let (one, two) = tokio::try_join!(
        t.client.get(part.clone()).send(),
        t.client.get(part).header("Range", "bytes=1-2").send()
    )?;
    assert_eq!(one.text().await?, "ABCD");
    assert_eq!(two.text().await?, "BC");
    assert_eq!(t.sent.load(Ordering::SeqCst), 4);
    t.release.send(true)?;
    wait(&t.core, raw).await?;
    assert_eq!(t.sent.load(Ordering::SeqCst), 8);
    t.server.abort();
    t.core.stop();
    let hot = Core::open(Layout::at(t.root.path())?)?;
    hot.listen(0).await?;
    let replay = link(&hot, raw).await?;
    let bytes = t
        .client
        .get(replay.join("part-1.ts")?)
        .send()
        .await?
        .text()
        .await?;
    assert_eq!(bytes, "EFGH");
    assert_eq!(t.sent.load(Ordering::SeqCst), 8);
    hot.stop();
    Ok(())
}
#[tokio::test]
async fn hls_initialization_and_non_overlapping_byte_ranges() -> Result<()> {
    let t = setup().await?;
    let raw = "http://unknown.example.test/range.m3u8";
    let u = link(&t.core, raw).await?;
    let media = t.client.get(u.clone()).send().await?.text().await?;
    assert!(media.contains("part-0.mp4") && !media.contains("BYTERANGE"));
    for (name, expected) in [
        ("part-2.m4s", "ijkl"),
        ("part-0.mp4", "abcd"),
        ("part-1.m4s", "efgh"),
    ] {
        assert_eq!(
            t.client.get(u.join(name)?).send().await?.text().await?,
            expected
        );
    }
    wait(&t.core, raw).await?;
    assert_eq!(t.sent.load(Ordering::SeqCst), 12);
    Ok(())
}
#[tokio::test]
async fn dash_timeline_with_audio_has_no_external_player_urls() -> Result<()> {
    let t = setup().await?;
    let raw = "http://unknown.example.test/stream.mpd";
    let u = link(&t.core, raw).await?;
    let manifest = t.client.get(u.clone()).send().await?.text().await?;
    assert!(
        manifest.contains("part-0.mp4")
            && manifest.contains("part-4.m4a")
            && !manifest.contains("sig=")
    );
    for (name, expected) in [
        ("part-4.m4a", "aud2"),
        ("part-2.mp4", "v002"),
        ("part-0.mp4", "init"),
    ] {
        assert_eq!(
            t.client.get(u.join(name)?).send().await?.text().await?,
            expected
        );
    }
    wait(&t.core, raw).await?;
    assert_eq!(t.sent.load(Ordering::SeqCst), 20);
    Ok(())
}
#[tokio::test]
async fn hls_and_dash_retry_only_the_interrupted_part() -> Result<()> {
    for (name, ext, first) in [("retry.m3u8", "ts", "ABCD"), ("retry.mpd", "mp4", "init")] {
        let t = setup().await?;
        t.release.send(true)?;
        let raw = format!("http://media.example.test/{name}");
        let id = t.core.add(&raw, "", None)?;
        wait(&t.core, &raw).await?;
        assert_eq!(t.core.item(&id)?.saved, 8);
        let u = link(&t.core, &raw).await?;
        for (i, expected) in [first, "EFGH"].into_iter().enumerate() {
            let part = u.join(&format!("part-{i}.{ext}"))?;
            assert_eq!(t.client.get(part).send().await?.text().await?, expected);
        }
        assert_eq!(t.first.load(Ordering::SeqCst), 1);
        assert_eq!(t.second.load(Ordering::SeqCst), 3);
    }
    Ok(())
}

#[tokio::test]
async fn incomplete_playlist_part_stops_after_three_attempts() -> Result<()> {
    let t = setup().await?;
    let raw = "http://media.example.test/retry.m3u8";
    let id = t.core.add(raw, "", None)?;
    assert!(wait(&t.core, raw).await.is_err());
    let item = t.core.item(&id)?;
    assert_eq!(item.status, Status::Failed);
    assert!(
        item.error
            .contains(&vrcue_core::i18n::text::stream_failed(3))
    );
    assert_eq!(item.saved, 4);
    assert_eq!(t.first.load(Ordering::SeqCst), 1);
    assert_eq!(t.second.load(Ordering::SeqCst), 3);
    Ok(())
}

#[tokio::test]
async fn unbounded_and_protected_media_do_not_spawn_transfers() -> Result<()> {
    let t = setup().await?;
    for name in ["live.m3u8", "key.m3u8", "protected.mpd"] {
        let req = request(&format!("http://mock.example.test/{name}"));
        assert!(!matches!(t.core.prepare_vrchat(req).await, Reply::Local(_)));
    }
    assert_eq!(t.sent.load(Ordering::SeqCst), 0);
    assert_eq!(t.core.library(Default::default()).total, 0);
    Ok(())
}

#[tokio::test]
async fn resume_reuses_verified_fragments_and_replaces_changed_versions() -> Result<()> {
    for changed in [false, true] {
        let t = setup().await?;
        let raw = if changed {
            "http://media.example.test/changes.m3u8"
        } else {
            "http://media.example.test/vod.m3u8"
        };
        let id = t.core.add(raw, "", None)?;
        timeout(Duration::from_secs(5), async {
            while t.second.load(Ordering::SeqCst) == 0 {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        assert_eq!(t.first.load(Ordering::SeqCst), 1);
        t.core.task(&id, "pause")?;
        timeout(Duration::from_secs(5), async {
            while t.core.item(&id).unwrap().busy {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await?;
        t.core.stop();
        t.release.send(true)?;
        let hot = Core::open(Layout::at(t.root.path())?)?;
        hot.listen(0).await?;
        hot.start_workers(false);
        let replay = link(&hot, raw).await?;
        let first = t
            .client
            .get(replay.join("part-0.ts")?)
            .send()
            .await?
            .text()
            .await?;
        assert_eq!(first, if changed { "WXYZ" } else { "ABCD" });
        wait(&hot, raw).await?;
        assert_eq!(t.first.load(Ordering::SeqCst), if changed { 2 } else { 1 });
        assert_eq!(
            t.client
                .get(replay.join("part-1.ts")?)
                .send()
                .await?
                .text()
                .await?,
            "EFGH"
        );
        hot.stop();
    }
    Ok(())
}
