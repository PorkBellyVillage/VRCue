//! Per-install, local-only pipes. Verify the peer executable before exchanging bytes.
mod player;
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
use std::path::{Path, PathBuf};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
};

#[derive(Clone, Copy)]
pub enum Channel {
    Manager,
    Browser,
    Player,
}
impl Channel {
    pub fn name(self, root: &Path) -> String {
        let app = root.to_string_lossy().to_lowercase();
        let key = hex::encode(Sha256::digest(app.as_bytes()));
        let role = match self {
            Self::Manager => "ui",
            Self::Browser => "browser",
            Self::Player => "media",
        };
        format!(r"\\.\pipe\VRCue-1-{role}-{}", &key[..32])
    }
}
pub fn image(pid: u32) -> Result<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: the OS writes at most len UTF-16 units. The owned handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        ensure!(!process.is_null(), "Peer is unavailable");
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        ensure!(ok != 0, "Peer identity unavailable");
    }
    Ok(OsString::from_wide(&buf[..len as usize]).into())
}
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}
pub fn client_id(pipe: &NamedPipeServer) -> Result<u32> {
    let mut pid = 0;
    // SAFETY: pipe remains borrowed and the PID buffer lives through the call.
    ensure!(
        unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } != 0,
        "Peer unavailable"
    );
    Ok(pid)
}
impl Channel {
    pub fn server(self, root: &Path, first: bool) -> std::io::Result<NamedPipeServer> {
        let mut options = ServerOptions::new();
        options
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .in_buffer_size(8192)
            .out_buffer_size(8192);
        let name = self.name(root);
        match self {
            Self::Manager | Self::Browser => options.create(name),
            Self::Player => player::create(&options, &name),
        }
    }
}
fn connect(root: &Path, channel: Channel) -> Result<NamedPipeClient> {
    let pipe = ClientOptions::new().open(channel.name(root))?;
    let mut pid = 0;
    // SAFETY: the handle and PID buffer remain valid during this synchronous call.
    ensure!(
        unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } != 0,
        "Service unavailable"
    );
    ensure!(
        same_path(&image(pid)?, &host_path(root)),
        "Unexpected service owner"
    );
    Ok(pipe)
}
pub fn host_path(root: &Path) -> PathBuf {
    let packaged = root.join("Tools/VRCueHost.exe");
    if cfg!(debug_assertions) && !packaged.is_file() {
        return root.join("VRCueHost.exe");
    }
    packaged
}
/// Windows reports ERROR_PIPE_BUSY between accepting a client and creating
/// the next instance. Retry only that brief gap. Missing or invalid services
/// must return immediately so playback can use the original resolver.
pub async fn open(root: &Path, channel: Channel) -> Result<NamedPipeClient> {
    for attempt in 0..=15 {
        match connect(root, channel) {
            Err(e)
                if attempt < 15
                    && e.downcast_ref::<std::io::Error>()
                        .and_then(std::io::Error::raw_os_error)
                        == Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32) =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            result => return result,
        }
    }
    unreachable!()
}
pub async fn receive<T: DeserializeOwned>(
    io: &mut (impl AsyncRead + Unpin),
    max: usize,
) -> Result<T> {
    let len = io.read_u32_le().await? as usize;
    ensure!(len > 0 && len <= max, "Invalid IPC packet size");
    let mut bytes = vec![0; len];
    io.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).context("Invalid IPC packet")
}
pub async fn send<T: Serialize>(
    io: &mut (impl AsyncWrite + Unpin),
    data: &T,
    max: usize,
) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= max, "IPC packet too large");
    io.write_u32_le(bytes.len() as u32).await?;
    io.write_all(&bytes).await?;
    io.flush().await?;
    Ok(())
}
