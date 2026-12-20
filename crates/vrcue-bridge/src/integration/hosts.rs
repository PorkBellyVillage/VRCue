//! Fixed-purpose hosts editor. Only the interactive connection flow can
//! request elevation. It accepts neither a filename nor an address.
use crate::protocol::{LEGACY, LOOPBACK};
use anyhow::{Result, ensure};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::ToSocketAddrs,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr,
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, ReplaceFileW,
    },
    System::{
        SystemInformation::GetSystemDirectoryW,
        Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
    },
    UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
};
const MAX: u64 = 4 * 1024 * 1024;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mapping {
    Missing,
    Local,
    Conflict,
}
fn parse(data: &[u8]) -> Mapping {
    if data.contains(&0) {
        return Mapping::Conflict;
    }
    let mut found = false;
    for line in data
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(data)
        .split(|b| *b == b'\n' || *b == b'\r')
    {
        let line = line.split(|b| *b == b'#').next().unwrap_or_default();
        let mut words = line
            .split(|b| b.is_ascii_whitespace())
            .filter(|s| !s.is_empty());
        let Some(ip) = words.next() else { continue };
        if words.any(|w| {
            w.strip_suffix(b".")
                .unwrap_or(w)
                .eq_ignore_ascii_case(LEGACY.as_bytes())
        }) {
            if ip != LOOPBACK.as_bytes() {
                return Mapping::Conflict;
            }
            found = true;
        }
    }
    if found {
        Mapping::Local
    } else {
        Mapping::Missing
    }
}
#[cfg(test)]
pub(crate) fn has_mapping(data: &[u8]) -> bool {
    parse(data) == Mapping::Local
}
fn system_file() -> Result<PathBuf> {
    let mut buf = [0u16; 1024];
    // SAFETY: the OS writes at most the specified number of UTF-16 units.
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    ensure!(len > 0 && len < buf.len(), "system");
    let path = PathBuf::from(String::from_utf16(&buf[..len])?).join("drivers/etc/hosts");
    for p in path.ancestors().take(4) {
        let Some(meta) = fs::symlink_metadata(p).map(Some).or_else(|e| {
            if p == path && e.kind() == std::io::ErrorKind::NotFound {
                Ok(None)
            } else {
                Err(e)
            }
        })?
        else {
            continue;
        };
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "unsafePath"
        );
        if p == path {
            ensure!(meta.is_file() && meta.len() <= MAX, "hosts");
        }
    }
    Ok(path)
}
pub(super) fn status() -> &'static str {
    let Ok(path) = system_file() else {
        return "unavailable";
    };
    let data = match fs::read(path) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return "missing",
        Err(_) => return "unavailable",
    };
    match parse(&data) {
        Mapping::Missing => "missing",
        Mapping::Conflict => "conflict",
        Mapping::Local => {
            let Ok(mut addrs) = (LEGACY, 80).to_socket_addrs() else {
                return "dns";
            };
            let local = |a: std::net::SocketAddr| a.ip() == std::net::Ipv4Addr::LOCALHOST;
            if addrs.next().is_some_and(local) && addrs.all(local) {
                "local"
            } else {
                "dns"
            }
        }
    }
}
fn edit(data: &[u8], id: Uuid, enable: bool) -> Result<Vec<u8>> {
    let entry = format!("{LOOPBACK} {LEGACY} # VRCue {id}");
    let mut out = data.to_vec();
    if enable {
        ensure!(parse(data) == Mapping::Missing, "hostsConflict");
        out.extend_from_slice(format!("\r\n{entry}\r\n").as_bytes());
        ensure!(out.len() as u64 <= MAX, "hosts");
    } else {
        let exact = format!("\r\n{entry}\r\n");
        if out.ends_with(exact.as_bytes()) {
            out.truncate(data.len() - exact.len());
        } else {
            out.clear();
            for line in data.split_inclusive(|b| *b == b'\n') {
                let raw = line.strip_suffix(b"\n").unwrap_or(line);
                if raw.strip_suffix(b"\r").unwrap_or(raw) != entry.as_bytes() {
                    out.extend_from_slice(line);
                }
            }
        }
    }
    Ok(out)
}
pub(super) fn owns(id: Uuid) -> bool {
    system_file()
        .and_then(|p| Ok(fs::read(p)?))
        .is_ok_and(|v| edit(&v, id, false).is_ok_and(|out| out != v))
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
/// Runs as a separate user-approved process. No application profile or
/// caller-controlled paths are read at this privilege level.
pub fn elevated(action: &str, token: &str) -> Result<()> {
    ensure!(matches!(action, "hosts-add" | "hosts-remove"), "hosts");
    let id = Uuid::parse_str(token)?;
    apply(system_file, id, action == "hosts-add")
}
fn apply(resolve: impl Fn() -> Result<PathBuf>, id: Uuid, add: bool) -> Result<()> {
    let path = resolve()?;
    let mut original = Vec::new();
    let mut locked = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(&path)
    {
        Ok(f) => Some(f),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(f) = &mut locked {
        f.take(MAX + 1).read_to_end(&mut original)?;
    }
    ensure!(original.len() as u64 <= MAX, "hosts");
    let next = edit(&original, id, add)?;
    if next == original {
        return Ok(());
    }
    let part = path.with_file_name(format!("vrcue-{}.tmp", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&part)?;
    let result = (|| -> Result<()> {
        file.write_all(&next)?;
        file.sync_all()?;
        drop(file);
        ensure!(resolve()? == path, "hosts");
        if locked.is_some() {
            ensure!(fs::read(&path)? == original, "changed");
            let (to, from) = (wide(&path), wide(&part));
            // SAFETY: both paths are fixed to the OS directory, NUL terminated
            // and live throughout the call. ReplaceFile preserves original ACLs.
            if unsafe {
                ReplaceFileW(
                    to.as_ptr(),
                    from.as_ptr(),
                    ptr::null(),
                    0,
                    ptr::null(),
                    ptr::null(),
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        } else {
            let (to, from) = (wide(&path), wide(&part));
            // SAFETY: atomic no-replace move inside the same system directory.
            ensure!(
                unsafe {
                    windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                        from.as_ptr(),
                        to.as_ptr(),
                        0,
                    )
                } != 0,
                "changed"
            );
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}
pub(super) fn prompt(exe: &Path, id: Uuid, add: bool) -> Result<()> {
    let file = wide(exe);
    let verb = wide(Path::new("runas"));
    let args = wide(Path::new(&format!(
        "{} {id}",
        if add { "hosts-add" } else { "hosts-remove" }
    )));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: args.as_ptr(),
        ..Default::default()
    };
    // SAFETY: the argument buffers remain live and the single child handle is closed.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let code = std::io::Error::last_os_error().raw_os_error();
            anyhow::bail!(if code == Some(1223) {
                "declined"
            } else {
                "hosts"
            });
        }
        ensure!(!info.hProcess.is_null(), "hosts");
        let mut code = 1;
        let ok = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(info.hProcess, &mut code) != 0;
        CloseHandle(info.hProcess);
        ensure!(ok && code == 0, "hosts");
    }
    ensure!(owns(id) == add, "hosts");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replaces_real_temp_file_reversibly() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("hosts");
        let get = || Ok(path.clone());
        let id = Uuid::new_v4();
        let old = b"# other program\r\n127.0.0.1 local.test";
        fs::write(&path, old)?;
        apply(get, id, true)?;
        assert_eq!(parse(&fs::read(&path)?), Mapping::Local);
        assert!(apply(get, id, true).is_err());
        apply(get, id, false)?;
        assert_eq!(fs::read(&path)?, old);
        assert_eq!(fs::read_dir(d.path())?.count(), 1);
        Ok(())
    }
    #[test]
    fn keeps_existing_comments_and_foreign_entries() {
        let id = Uuid::new_v4();
        let input = b"\xef\xbb\xbf# notes\n127.0.0.1 test.local";
        let result = edit(input, id, true).unwrap();
        assert_eq!(parse(&result), Mapping::Local);
        assert!(edit(&result, id, true).is_err());
        assert_eq!(edit(&result, Uuid::new_v4(), false).unwrap(), result);
        assert_eq!(edit(&result, id, false).unwrap(), input);
        assert!(edit(b"192.0.2.1 localhost.youtube.com", id, true).is_err());
        assert!(edit(b"\0a", id, true).is_err());
    }
}
