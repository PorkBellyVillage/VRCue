//! Windows playback decoders. This runs in the desktop/tray process only.
#[cfg(test)]
mod tests;
mod windows;

use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Child,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};
use tauri::State;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Codec {
    Vp9,
    Av1,
    Hevc,
    Ac3,
    Mpeg2,
    Vorbis,
    H264,
    Aac,
}

use Codec::*;
const CODECS: [Codec; 8] = [Vp9, Av1, Hevc, Ac3, Mpeg2, Vorbis, H264, Aac];

impl Codec {
    // Store handles entitlement for OEM packages. Never target paid HEVC.
    fn free_extension(self) -> Option<&'static str> {
        match self {
            Vp9 => Some("9N4D0MSMP0PT"),
            Av1 => Some("9MVZQVXJBQ9V"),
            Mpeg2 => Some("9N95Q1ZZPMH4"),
            Vorbis => Some("9N5TDP8VCMHS"),
            Hevc => Some("9N4WGH0Z6VHQ"),
            Ac3 => Some("9NVJQJBDKN97"),
            H264 | Aac => None,
        }
    }

    fn help(self) -> String {
        let language = if vrcue_core::i18n::active() == "zh-CN" {
            "zh-cn"
        } else {
            "en-us"
        };
        match self {
            H264 | Aac => format!(
                "https://support.microsoft.com/{language}/windows/experience/platform-variants/media-feature-pack-for-windows-n"
            ),
            _ => format!(
                "https://apps.microsoft.com/detail/{}",
                self.free_extension().unwrap()
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Status {
    Checking,
    Ready,
    Missing,
    Unknown,
    Queued,
    Installing,
    Cancelled,
    NoWinget,
    Failed,
    Timeout,
    Unverified,
}

#[derive(Clone, Copy, Serialize)]
struct Item {
    codec: Codec,
    status: Status,
    free: bool,
}

#[derive(Clone, Serialize)]
pub struct Report {
    automatic: bool,
    running: bool,
    cancelling: bool,
    items: [Item; CODECS.len()],
}

#[derive(Clone)]
pub struct Decoders {
    disabled: PathBuf,
    report: Arc<Mutex<Report>>,
    // Keep the handle to our child only. Never cancel another user's Store jobs.
    child: Arc<Mutex<Option<Child>>>,
}

impl Decoders {
    pub fn new(data: &Path) -> Self {
        let disabled = data.join("CodecAutoInstall.disabled");
        let automatic = matches!(disabled.try_exists(), Ok(false));
        Self {
            disabled,
            report: Arc::new(Mutex::new(Report {
                automatic,
                running: false,
                cancelling: false,
                items: CODECS.map(|codec| Item {
                    codec,
                    free: codec.free_extension().is_some(),
                    status: Status::Checking,
                }),
            })),
            child: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Report> {
        self.report.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn startup(&self, playback: bool) {
        // A player request may start the tray, but never a Store install.
        let automatic = !playback && self.lock().automatic;
        // Leave time to cancel from Diagnostics before the first Store request.
        self.start(automatic, Duration::from_secs(10));
    }

    fn start(&self, install: bool, delay: Duration) {
        {
            let mut r = self.lock();
            if r.running {
                return;
            }
            r.running = true;
            r.items.iter_mut().for_each(|i| i.status = Status::Checking);
        }
        let worker = self.clone();
        let task = thread::Builder::new()
            .name("decoders".into())
            .spawn(move || {
                if let Ok(_apartment) = windows::Apartment::init() {
                    worker.run(
                        install,
                        delay,
                        |codec| windows::available(codec, || worker.lock().cancelling),
                        |id| worker.install(id),
                    );
                }
                worker.finish();
            });
        if task.is_err() {
            self.finish();
        }
    }

    fn run(
        &self,
        install: bool,
        delay: Duration,
        mut probe: impl FnMut(Codec) -> Option<bool>,
        mut download: impl FnMut(&'static str) -> Result<(), Status>,
    ) {
        use Status::*;
        let mut queue = Vec::new();
        for (index, codec) in CODECS.into_iter().enumerate() {
            if self.lock().cancelling {
                return;
            }
            let result = probe(codec);
            let mut r = self.lock();
            if r.cancelling {
                return;
            }
            r.items[index].status = match (result, codec.free_extension()) {
                (Some(true), _) => Ready,
                // A failed probe is never evidence of a missing decoder.
                (None, _) => Unknown,
                (Some(false), Some(id)) if install => {
                    queue.push((index, codec, id));
                    Queued
                }
                (Some(false), _) => Missing,
            };
        }
        if queue.is_empty() || !self.wait(delay) {
            return;
        }
        for (index, codec, id) in queue {
            if self.lock().cancelling {
                return;
            }
            // A previous extension or a concurrent Store update may have fixed it.
            let status = match probe(codec) {
                Some(true) => Ready,
                None => Unknown,
                Some(false) => {
                    if self.lock().cancelling {
                        return;
                    }
                    self.lock().items[index].status = Installing;
                    match download(id) {
                        Err(error) => error,
                        Ok(()) => {
                            // Store registration can lag the WinGet exit code.
                            let mut result = Unverified;
                            for _ in 0..4 {
                                if !self.wait(Duration::from_millis(500)) {
                                    return;
                                }
                                if probe(codec) == Some(true) {
                                    result = Ready;
                                    break;
                                }
                            }
                            result
                        }
                    }
                }
            };
            let mut r = self.lock();
            if r.cancelling {
                return;
            }
            r.items[index].status = status;
        }
    }

    fn wait(&self, duration: Duration) -> bool {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            if self.lock().cancelling {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
        }
        !self.lock().cancelling
    }

    fn finish(&self) {
        let mut r = self.lock();
        let unfinished = if r.cancelling {
            Status::Cancelled
        } else {
            Status::Unknown
        };
        for item in &mut r.items {
            if matches!(
                item.status,
                Status::Checking | Status::Queued | Status::Installing
            ) {
                item.status = unfinished;
            }
        }
        r.running = false;
        r.cancelling = false;
    }

    pub fn cancel(&self) {
        // Same lock order as run_child. A later run cannot inherit this cancel.
        let mut slot = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = self.lock();
        if !r.running {
            return;
        }
        r.cancelling = true;
        if let Some(child) = slot.as_mut() {
            let _ = child.kill();
        }
    }

    fn set_automatic(&self, enabled: bool) -> anyhow::Result<()> {
        if enabled {
            vrcue_core::paths::remove_if_present(&self.disabled)?;
        } else {
            self.cancel();
            if !self.disabled.try_exists()? {
                std::fs::File::create_new(&self.disabled)?;
            }
        }
        self.lock().automatic = enabled;
        if enabled {
            self.start(true, Duration::ZERO);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Check,
    Install,
    Cancel,
    Enable,
    Disable,
}

#[tauri::command]
pub fn codec_status(decoders: State<'_, Decoders>) -> Report {
    decoders.lock().clone()
}

#[tauri::command]
pub async fn codec_action(decoders: State<'_, Decoders>, action: Action) -> Result<Report, ()> {
    match action {
        Action::Check => decoders.start(false, Duration::ZERO),
        Action::Install => decoders.start(true, Duration::ZERO),
        Action::Cancel => decoders.cancel(),
        Action::Enable | Action::Disable => decoders
            .set_automatic(matches!(action, Action::Enable))
            .map_err(|_| ())?,
    }
    Ok(decoders.lock().clone())
}

#[tauri::command]
pub fn codec_help(codec: Codec) -> Result<(), ()> {
    crate::system::open_url(&codec.help()).map_err(|_| ())
}
