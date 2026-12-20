//! One update session per desktop process, even if the tray destroys and
//! recreates the main WebView. Snapshots only read memory, never the network.
mod github;
pub mod portable;

use github::Package;
use serde::Serialize;
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager, State};
use tokio::sync::oneshot;
use vrcue_runtime::{Client, Op};

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Issue {
    Network,
    Limited,
    Unavailable,
    Package,
    Integrity,
    Disk,
    Playback,
    Busy,
    Unpackaged,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Preparing,
    Restarting,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    phase: Phase,
    package: Option<Package>,
    prompt: bool,
    downloaded: u64,
    issue: Option<Issue>,
}

#[derive(Default)]
struct Session {
    status: Status,
    cancel: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
pub struct Updater(Mutex<Session>);

impl Updater {
    fn lock(&self) -> std::sync::MutexGuard<'_, Session> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        self.lock().status.clone()
    }

    async fn check(&self, engine: &Client) -> Result<bool, Issue> {
        {
            let mut session = self.lock();
            if session.status.phase != Phase::Idle {
                return Err(Issue::Busy);
            }
            session.status.phase = Phase::Checking;
        }
        let result = github::latest(&engine.preferences()).await;
        let mut session = self.lock();
        session.status.phase = Phase::Idle;
        let package = result?;
        let prompt = package.is_some();
        session.status = Status {
            package,
            prompt,
            ..Default::default()
        };
        Ok(prompt)
    }

    async fn install(&self, engine: &Client, package: Package) -> Result<bool, Issue> {
        let root = engine.paths.root.clone();
        if !portable::packaged(&root) {
            return Err(Issue::Unpackaged);
        }
        let (tx, rx) = oneshot::channel();
        self.lock().cancel = Some(tx);
        let download = async {
            ready(engine).await?;
            let file = tempfile::tempfile_in(&root).map_err(|_| Issue::Disk)?;
            github::download(&package, &engine.preferences(), file, |n| {
                self.lock().status.downloaded = n;
            })
            .await
        };
        let file = tokio::select! {
            _ = rx => return Ok(false),
            result = tokio::time::timeout(Duration::from_secs(1800), download) => result.map_err(|_| Issue::Network)??,
        };
        {
            let mut session = self.lock();
            // A cancellation can coincide with the final network chunk.
            if session.cancel.take().is_none() {
                return Ok(false);
            }
            session.status.phase = Phase::Preparing;
        }
        let stage = tokio::task::spawn_blocking(move || portable::prepare(&root, file))
            .await
            .map_err(|_| Issue::Disk)??;
        // Playback may have started while downloading. Never kill a running host.
        ready(engine).await?;
        portable::launch(stage, engine.host_pid(), vrcue_core::i18n::active())?;
        Ok(true)
    }
}

async fn ready(engine: &Client) -> Result<(), Issue> {
    if crate::commands::bridge_blocker().await.is_some()
        || engine
            .call::<bool>(Op::PlaybackBusy)
            .await
            .map_err(|_| Issue::Busy)?
    {
        return Err(Issue::Playback);
    }
    Ok(())
}

pub fn startup(app: &AppHandle) {
    app.manage(Updater::default());
    let engine = app.state::<Client>();
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--cleanup-update")
        && let Some(name) = args.next().and_then(|v| v.into_string().ok())
    {
        // A restart completes this session. Avoid a second check or a prompt
        // loop if the previous version had to be restored.
        portable::cleanup(&engine.paths.root, &name);
    } else if engine.preferences().check_updates {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = app.state::<Updater>().check(&app.state::<Client>()).await;
        });
    }
}

#[tauri::command]
pub async fn check_update(
    engine: State<'_, Client>,
    updates: State<'_, Updater>,
) -> Result<bool, Issue> {
    updates.check(&engine).await
}

#[tauri::command]
pub fn dismiss_update(updates: State<'_, Updater>) {
    let mut session = updates.lock();
    if session.status.phase == Phase::Idle {
        session.status.prompt = false;
    }
}

#[tauri::command]
pub fn cancel_update(updates: State<'_, Updater>) {
    if let Some(tx) = updates.lock().cancel.take() {
        let _ = tx.send(());
    }
}

#[tauri::command]
pub fn open_release() -> Result<(), String> {
    crate::system::open_url(&github::page()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_update(
    version: String,
    app: AppHandle,
    engine: State<'_, Client>,
    updates: State<'_, Updater>,
) -> Result<(), Issue> {
    let package = {
        let mut session = updates.lock();
        let status = &mut session.status;
        if status.phase != Phase::Idle {
            return Err(Issue::Busy);
        }
        let package = status
            .package
            .as_ref()
            .filter(|p| p.version == version)
            .ok_or(Issue::Package)?
            .clone();
        status.phase = Phase::Downloading;
        status.prompt = true;
        status.downloaded = 0;
        status.issue = None;
        package
    };
    let result = updates.install(&engine, package).await;
    if matches!(result, Ok(true)) {
        updates.lock().status.phase = Phase::Restarting;
        app.exit(0);
    } else {
        let mut session = updates.lock();
        session.cancel = None;
        session.status.phase = Phase::Idle;
        session.status.issue = result.err();
    }
    Ok(())
}
