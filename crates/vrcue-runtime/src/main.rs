#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! One owner of SQLite, transfers and playback leases per portable install.
//! Playback starts the worker first. Tray startup never blocks the player.
mod dispatch;
use anyhow::{Context, Result, ensure};
use std::{
    env,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::NamedPipeServer,
    sync::Semaphore,
    time::timeout,
};
use vrcue_bridge::{
    install::Game,
    pipe::{self, Channel},
    protocol::{self, Reply},
};
use vrcue_core::{
    Core,
    i18n::{self, event},
    paths::Layout,
};
use vrcue_runtime::{COMMAND_LIMIT, Op, RESPONSE_LIMIT};

fn desktop(pid: u32, root: &Path) -> bool {
    pid != 0 && pipe::image(pid).is_ok_and(|p| pipe::same_path(&p, &root.join("VRCue.exe")))
}
struct Service {
    core: Arc<Core>,
    owner: AtomicU32,
    detached: parking_lot::Mutex<Detached>,
    limit: Semaphore,
}
#[derive(Default)]
struct Detached {
    request: Option<Instant>,
    tray_attempt: Option<Instant>,
}
impl Service {
    fn present(&self) -> bool {
        desktop(self.owner.load(Ordering::Acquire), &self.core.paths.root)
    }
    fn wake_tray(&self, game: Game) {
        let mut detached = self.detached.lock();
        if self.present() {
            return;
        }
        let now = Instant::now();
        detached.request = Some(now);
        // Coalesce simultaneous cold requests. Attach clears the cooldown so
        // the next playback can also recover a desktop that has since exited.
        if detached
            .tray_attempt
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        detached.tray_attempt = Some(now);
        let core = self.core.clone();
        tokio::task::spawn_blocking(move || {
            if game.start_tray(&core.paths.root).is_err() {
                core.logs.warn("resolver", event::tray_start_failed());
            }
        });
    }
    async fn manager(&self, mut pipe: NamedPipeServer) -> Result<()> {
        let pid = pipe::client_id(&pipe)?;
        ensure!(desktop(pid, &self.core.paths.root), "Client mismatch");
        let op: Op = pipe::receive(&mut pipe, COMMAND_LIMIT).await?;
        if matches!(op, Op::Attach(_)) {
            ensure!(
                !self.present() || self.owner.load(Ordering::Acquire) == pid,
                "Already attached"
            );
            self.owner.store(pid, Ordering::Release);
            *self.detached.lock() = Detached::default();
        }
        ensure!(
            pid == self.owner.load(Ordering::Acquire),
            "Not the active desktop"
        );
        let outcome = dispatch::dispatch(&self.core, op).await;
        let (ok, data) = match outcome {
            Ok(data) if data.len() <= RESPONSE_LIMIT => (1, data),
            Ok(_) => (0, b"Response too large".to_vec()),
            Err(e) => (0, vrcue_core::logs::redact(&format!("{e:#}")).into_bytes()),
        };
        pipe.write_u8(ok).await?;
        pipe.write_u32_le(data.len() as u32).await?;
        pipe.write_all(&data).await?;
        let _ = pipe.read_u8().await;
        Ok(())
    }
    async fn browser(&self, mut pipe: NamedPipeServer) -> Result<()> {
        let path = pipe::image(pipe::client_id(&pipe)?)?;
        ensure!(
            pipe::same_path(&path, &self.core.paths.tools.join("VRCueBrowser.exe"))
                && self.present(),
            "Browser client mismatch"
        );
        let request: serde_json::Value = pipe::receive(&mut pipe, 256 * 1024).await?;
        let raw = request
            .get("cookies")
            .and_then(|s| s.as_str())
            .unwrap_or_default();
        let initial = request
            .get("connect")
            .and_then(|s| s.as_bool())
            .unwrap_or(false);
        let response = if !self.core.extension_enabled() {
            serde_json::json!({"ok":false,"error":"disconnected"})
        } else {
            match self.core.import_extension(
                raw,
                initial,
                request
                    .get("connection")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
            ) {
                Ok(()) => {
                    serde_json::json!({"ok":true, "connection":self.core.extension_connection()})
                }
                Err(_) => serde_json::json!({"ok":false,"error":"sign-in"}),
            }
        };
        pipe::send(&mut pipe, &response, 4096).await
    }
    async fn player(&self, mut pipe: NamedPipeServer) -> Result<()> {
        let path = pipe::image(pipe::client_id(&pipe)?)?;
        let game = Game::current()?;
        game.authenticate_player(&path, &self.core.paths.root)?;
        let request: protocol::Request = pipe::receive(&mut pipe, protocol::LIMIT).await?;
        if let Some(url) = protocol::public_http(&request.input)
            && let Some(domain) = url.host_str()
            && request.resolved.is_none()
            && !request.login_required
        {
            self.core
                .logs
                .info("resolver", event::bridge_received(domain));
        }
        let result = if self.core.listen_port() == 0 {
            Reply::Original
        } else if request.input == protocol::CHECK {
            Reply::Ready
        } else {
            if !self.present() && request.can_wake() {
                self.wake_tray(game);
            }
            timeout(Duration::from_secs(10), self.core.prepare_vrchat(request))
                .await
                .unwrap_or_else(|_| {
                    self.core.logs.warn("resolver", event::bridge_timeout());
                    Reply::Original
                })
        };
        pipe::send(&mut pipe, &result, protocol::LIMIT).await?;
        let _ = pipe.read_u8().await;
        Ok(())
    }
    fn accept(self: &Arc<Self>, connection: NamedPipeServer, channel: Channel) {
        let service = self.clone();
        tokio::spawn(async move {
            let Ok(_slot) = service.limit.try_acquire() else {
                return;
            };
            // EOF before an operation is normal during shutdown or a failed peer check.
            match channel {
                Channel::Browser => {
                    let _ = timeout(Duration::from_secs(10), service.browser(connection)).await;
                }
                Channel::Manager => {
                    let _ = timeout(Duration::from_secs(30), service.manager(connection)).await;
                }
                Channel::Player => {
                    match timeout(Duration::from_secs(13), service.player(connection)).await {
                        Ok(Ok(())) => (),
                        Ok(Err(e)) => {
                            let code = e
                                .downcast_ref::<std::io::Error>()
                                .and_then(std::io::Error::raw_os_error);
                            let stage = match e.to_string().as_str() {
                                "Resolver mismatch" => "IPC-01",
                                "Peer unavailable"
                                | "Peer is unavailable"
                                | "Peer identity unavailable" => "IPC-02",
                                _ => "IPC-03",
                            };
                            // Only a stage and the numeric OS error reach the log.
                            let detail =
                                code.map_or_else(|| stage.to_owned(), |v| format!("{stage}/{v}"));
                            service
                                .core
                                .logs
                                .warn("resolver", event::bridge_peer(detail));
                        }
                        Err(_) => service.core.logs.warn("resolver", event::bridge_timeout()),
                    }
                }
            }
        });
    }
}
#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next().context("Launch VRCue.exe")?;
    let pid = args.next().context("Missing owner")?.parse::<u32>()?;
    let system = args.next().unwrap_or_default();
    let exe = env::current_exe()?;
    let dir = exe.parent().context("Missing product folder")?;
    let root = if dir.ends_with("Tools") {
        dir.parent().context("Missing product folder")?
    } else {
        dir
    };
    let owner = match mode.as_str() {
        "--owner" if desktop(pid, root) => pid,
        "--player" => {
            let game = Game::current()?;
            game.authenticate_player(&pipe::image(pid)?, root)?;
            ensure!(
                pipe::same_path(&game.binding()?.root, root),
                "Resolver mismatch"
            );
            0
        }
        _ => anyhow::bail!("Launch VRCue.exe"),
    };
    let mut ui = Channel::Manager.server(root, true)?;
    let mut player = Channel::Player.server(root, true)?;
    let mut browser = Channel::Browser.server(root, true)?;
    i18n::set_language("auto", &system);
    let core = Core::open(Layout::at(root)?)?;
    let prefs = core.preferences();
    i18n::set_language(&prefs.language, &system);
    let port = prefs.media_port;
    // A previous instance can still be releasing its listener after a quick restart.
    let mut listening = core.listen(port).await;
    for _ in 0..8 {
        if !listening.as_ref().is_err_and(|e| {
            e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
        }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        listening = core.listen(port).await;
    }
    if let Err(e) = listening {
        core.logs.warn("playback", event::server_fallback(port, e));
        if let Err(e) = core.listen(0).await {
            core.logs.error("playback", event::server_failed(e))
        }
    }
    core.start_workers(true);
    let service = Arc::new(Service {
        core: core.clone(),
        owner: AtomicU32::new(owner),
        detached: parking_lot::Mutex::new(Detached {
            request: (owner == 0).then(Instant::now),
            ..Default::default()
        }),
        limit: Semaphore::new(64),
    });
    let mut check = tokio::time::interval(Duration::from_millis(750));
    loop {
        tokio::select! {
            result=ui.connect()=>{
                result?;
                let ready=std::mem::replace(&mut ui,Channel::Manager.server(root,false)?);
                service.accept(ready,Channel::Manager);
            }
            result=browser.connect()=>{
                result?;
                let ready=std::mem::replace(&mut browser,Channel::Browser.server(root,false)?);
                service.accept(ready,Channel::Browser);
            }
            result=player.connect()=>{
                result?;
                let ready=std::mem::replace(&mut player,Channel::Player.server(root,false)?);
                service.accept(ready,Channel::Player);
            }
            _=check.tick()=>{
                if !service.present() && service.limit.available_permits() == 64 {
                    // Allow time for the first range request, even before a
                    // game session exists. Keep extraction alive during play.
                    let recent = service.detached.lock().request
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(15));
                    if !recent && !core.has_playback(|| Game::blocker() == Some("game")) {
                        break;
                    }
                }
            }
        }
    }
    core.stop();
    Ok(())
}
