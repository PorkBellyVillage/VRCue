use super::{Codec, Decoders, Status};
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows::{
    Media::Core::{CodecCategory, CodecKind, CodecQuery, CodecSubtypes},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

pub(super) struct Apartment;

impl Apartment {
    pub fn init() -> windows_core::Result<Self> {
        // SAFETY: the desktop worker owns this thread for the entire scan.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balanced with the successful initialization on this thread.
        unsafe { RoUninitialize() };
    }
}

pub(super) fn available(codec: Codec, stopped: impl Fn() -> bool) -> Option<bool> {
    use Codec::*;
    use CodecKind as Kind;
    use CodecSubtypes as Sub;
    // Query the decoder registered with Windows, including OEM implementations.
    // AV01 is the MFVideoFormat_AV1 FOURCC. Vorbis uses MFAudioFormat_Vorbis.
    let (kind, subtype) = match codec {
        Vp9 => (Kind::Video, Sub::VideoFormatVP90().ok()?),
        Av1 => (Kind::Video, "AV01".into()),
        Hevc => (Kind::Video, Sub::VideoFormatHevc().ok()?),
        Ac3 => (Kind::Audio, Sub::AudioFormatDolbyAC3().ok()?),
        Mpeg2 => (Kind::Video, Sub::VideoFormatMpeg2().ok()?),
        Vorbis => (Kind::Audio, "{8D2FD10B-5841-4A6B-8905-588FEC1ADED9}".into()),
        H264 => (Kind::Video, Sub::VideoFormatH264().ok()?),
        Aac => (Kind::Audio, Sub::AudioFormatAac().ok()?),
    };
    let op = CodecQuery::new()
        .ok()?
        .FindAllAsync(kind, CodecCategory::Decoder, &subtype)
        .ok()?;
    let start = Instant::now();
    while op.Status().ok()? == windows_future::AsyncStatus::Started {
        if stopped() || start.elapsed() >= Duration::from_secs(5) {
            let _ = op.Cancel();
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Some(op.GetResults().ok()?.Size().ok()? > 0)
}

fn winget(id: &str) -> Option<Command> {
    // Do not search PATH or the portable directory for an executable.
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    if !local.is_absolute() {
        return None;
    }
    let folder = local.join(r"Microsoft\WindowsApps\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe");
    let mut cmd = Command::new(folder.join("winget.exe"));
    cmd.current_dir(folder)
        .args([
            "install",
            "--source",
            "msstore",
            "--id",
            id,
            "--exact",
            "--no-upgrade",
            "--silent",
            "--disable-interactivity",
            "--authentication-mode",
            "silent",
            "--accept-source-agreements",
            "--accept-package-agreements",
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(cmd)
}

impl Decoders {
    pub(super) fn install(&self, id: &str) -> Result<(), Status> {
        if matches!(id, "9N4WGH0Z6VHQ" | "9NVJQJBDKN97")
            && let Some(cmd) = store(id)
        {
            match self.run_child(cmd, Duration::from_secs(600)) {
                // Older Windows installations may not have Store CLI yet.
                Err(Status::NoWinget) => {}
                result => return result,
            }
        }
        let cmd = winget(id).ok_or(Status::NoWinget)?;
        self.run_child(cmd, Duration::from_secs(180))
    }

    fn run_child(&self, mut cmd: Command, timeout: Duration) -> Result<(), Status> {
        let child = || self.child.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut slot = child();
            if self.lock().cancelling {
                return Err(Status::Cancelled);
            }
            *slot = Some(cmd.spawn().map_err(|_| Status::NoWinget)?);
        }
        let start = Instant::now();
        loop {
            let cancelled = !self.wait(Duration::from_millis(200));
            let mut slot = child();
            let process = slot.as_mut().expect("only this worker replaces the child");
            let result = if cancelled {
                Err(Status::Cancelled)
            } else if start.elapsed() >= timeout {
                Err(Status::Timeout)
            } else {
                match process.try_wait() {
                    Ok(None) => continue,
                    Ok(Some(code)) if code.success() => Ok(()),
                    _ => Err(Status::Failed),
                }
            };
            if result.is_err() {
                let _ = process.kill();
                let _ = process.wait();
            }
            *slot = None;
            return result;
        }
    }
}

fn store(id: &str) -> Option<Command> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    if !local.is_absolute() {
        return None;
    }
    let folder = local.join(r"Microsoft\WindowsApps\Microsoft.WindowsStore_8wekyb3d8bbwe");
    let mut cmd = Command::new(folder.join("store.exe"));
    // JSONL mode is non-interactive and waits for the Store operation.
    cmd.current_dir(folder)
        .args(["install", id, "--format", "jsonl"])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Some(cmd)
}

#[test]
fn cancel_and_timeout_reap_only_the_owned_child() {
    fn sleeper() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "codecs::windows::child_fixture"])
            .env("VRCUE_TEST_SLEEP", "1")
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null());
        cmd
    }
    let task = Decoders::new(&std::env::temp_dir());
    task.lock().running = true;
    assert_eq!(
        task.run_child(sleeper(), Duration::from_millis(100)),
        Err(Status::Timeout)
    );
    assert!(task.child.lock().unwrap().is_none());
    let worker = task.clone();
    let handle = std::thread::spawn(move || worker.run_child(sleeper(), Duration::from_secs(8)));
    let start = Instant::now();
    while task.child.lock().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(4));
        std::thread::sleep(Duration::from_millis(10));
    }
    task.cancel();
    assert_eq!(handle.join().unwrap(), Err(Status::Cancelled));
    assert!(task.child.lock().unwrap().is_none());
}

#[test]
fn child_fixture() {
    if std::env::var_os("VRCUE_TEST_SLEEP").is_some() {
        std::thread::sleep(Duration::from_secs(15));
    }
}

#[test]
#[ignore = "read-only check of the current Windows media installation"]
fn inspect_decoders() {
    let _apartment = Apartment::init().unwrap();
    for codec in super::CODECS {
        println!("{codec:?} {:?}", available(codec, || false));
    }
}
