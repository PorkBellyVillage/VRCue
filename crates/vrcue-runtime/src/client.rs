use super::{COMMAND_LIMIT, Op, RESPONSE_LIMIT};
use anyhow::{Context, Result, bail, ensure};
use parking_lot::RwLock;
use serde::de::DeserializeOwned;
use std::sync::atomic::{AtomicU32, Ordering};
use std::{os::windows::process::CommandExt, process::Command, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Mutex,
    time::{sleep, timeout},
};
use vrcue_bridge::pipe::{self, Channel};
use vrcue_core::{model::Preferences, paths::Layout};

pub struct Client {
    pub paths: Layout,
    prefs: RwLock<Preferences>,
    language: &'static str,
    starting: Mutex<()>,
    host_pid: AtomicU32,
}
impl Client {
    pub async fn open(paths: Layout, language: &'static str) -> Result<Self> {
        let c = Self {
            paths,
            prefs: Default::default(),
            language,
            starting: Mutex::new(()),
            host_pid: AtomicU32::new(0),
        };
        c.attach().await?;
        Ok(c)
    }
    pub fn host_pid(&self) -> u32 {
        self.host_pid.load(Ordering::Acquire)
    }
    pub fn preferences(&self) -> Preferences {
        self.prefs.read().clone()
    }
    pub fn update(&self, p: Preferences) {
        *self.prefs.write() = p;
    }
    pub fn folder(&self, name: &str) -> Result<std::path::PathBuf> {
        match name {
            "cache" => self.paths.cache(&self.prefs.read().cache_dir),
            "logs" => Ok(self.paths.logs.clone()),
            _ => bail!("Unknown tray folder"),
        }
    }
    fn connected(&self, (prefs, pid): (Preferences, u32)) {
        self.host_pid.store(pid, Ordering::Release);
        self.update(prefs);
    }
    /// Tray mode has no WebView polling snapshots. The desktop still owns
    /// worker recovery, and never starts another desktop or installer.
    pub async fn supervise(&self) {
        let host = pipe::host_path(&self.paths.root);
        let mut backoff = 1;
        loop {
            sleep(Duration::from_secs(backoff)).await;
            let pid = self.host_pid();
            if pipe::image(pid).is_ok_and(|p| pipe::same_path(&p, &host)) {
                backoff = 1;
            } else if self.attach().await.is_err() {
                backoff = (backoff * 2).min(30);
            }
        }
    }
    async fn attach(&self) -> Result<()> {
        let _one = self.starting.lock().await;
        let op = Op::Attach(self.language.to_owned());
        if let Ok(p) = self.exchange(&op).await {
            self.connected(p);
            return Ok(());
        }
        for attempt in 0..2 {
            let mut child = Command::new(pipe::host_path(&self.paths.root))
                .current_dir(&self.paths.root)
                .creation_flags(0x0800_0000)
                .args(["--owner", &std::process::id().to_string(), self.language])
                .spawn()
                .context("VRCueHost.exe")?;
            for _ in 0..120 {
                sleep(Duration::from_millis(80)).await;
                if let Ok(p) = self.exchange(&op).await {
                    self.connected(p);
                    return Ok(());
                }
                if let Some(code) = child.try_wait()? {
                    // A previous owner may still be draining a movie. Retry that
                    // process before treating the launch as a failure.
                    // The old pipe may have been closing at exactly the instant of
                    // Attach. Start again only after that pipe has disappeared.
                    sleep(Duration::from_millis(120)).await;
                    if let Ok(p) = self.exchange(&op).await {
                        self.connected(p);
                        return Ok(());
                    }
                    if attempt == 0 {
                        break;
                    }
                    bail!("VRCueHost.exe · {code}");
                }
            }
            if child.try_wait()?.is_none() {
                break;
            }
        }
        bail!("VRCueHost.exe · startup timed out")
    }
    /// Only read-only polling can restart a crashed service. Never replay a
    /// command with side effects after an interrupted response.
    pub async fn call<T: DeserializeOwned>(&self, op: Op) -> Result<T> {
        match self.exchange(&op).await {
            Err(e) if matches!(op, Op::Snapshot) && e.is::<std::io::Error>() => {
                self.attach().await?;
                self.exchange(&op).await
            }
            result => result,
        }
    }
    async fn exchange<T: DeserializeOwned>(&self, op: &Op) -> Result<T> {
        let response = timeout(Duration::from_secs(30), async {
            let mut c = pipe::open(&self.paths.root, Channel::Manager).await?;
            pipe::send(&mut c, op, COMMAND_LIMIT).await?;
            let ok = c.read_u8().await?;
            let size = c.read_u32_le().await? as usize;
            ensure!(size <= RESPONSE_LIMIT, "IPC response too large");
            let mut bytes = vec![0u8; size];
            c.read_exact(&mut bytes).await?;
            let _ = c.write_u8(1).await;
            ensure!(ok == 1, "{}", String::from_utf8_lossy(&bytes));
            Ok(bytes)
        })
        .await??;
        Ok(serde_json::from_slice(&response)?)
    }
}
