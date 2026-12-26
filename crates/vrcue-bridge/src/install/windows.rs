//! Windows file provenance checks. Never invoke a candidate to identify it.
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, io::FromRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW},
        SECURITY_ATTRIBUTES,
        WinTrust::*,
    },
    Storage::FileSystem::{
        CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
        GetFileVersionInfoSizeW, GetFileVersionInfoW, MOVEFILE_REPLACE_EXISTING,
        MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW, VerQueryValueW,
    },
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
    System::Threading::{CREATE_NO_WINDOW, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW},
};
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// The resolver's output is a pipe read to EOF by the player. Redirecting
/// stdio alone can still leave inherited copies of those handles open in the
/// worker. Do not inherit *any* handles from the short-lived resolver.
pub(super) fn start_player_host(host: &Path, root: &Path) -> io::Result<()> {
    let mut args: Vec<u16> = format!("VRCueHost.exe --player {}", std::process::id())
        .encode_utf16()
        .chain([0])
        .collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut child = PROCESS_INFORMATION::default();
    // SAFETY: lpApplicationName is the pinned absolute path. The command line
    // is mutable, terminated and contains no player input. No handles escape.
    unsafe {
        if CreateProcessW(
            wide(host).as_ptr(),
            args.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_NO_WINDOW,
            ptr::null(),
            wide(root).as_ptr(),
            &startup,
            &mut child,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        CloseHandle(child.hThread);
        CloseHandle(child.hProcess);
    }
    Ok(())
}

/// Only our new bridge image needs the normal user label. An executable
/// inheriting LocalLow's label cannot start a worker that writes the cache.
/// Leave the directory, official resolver, backups and existing ACLs alone.
pub(super) fn create_bridge(path: &Path) -> io::Result<File> {
    let label: Vec<u16> = "S:(ML;;NW;;;ME)".encode_utf16().chain([0]).collect();
    let mut descriptor = ptr::null_mut();
    // SAFETY: both strings are terminated. CreateFile copies the security
    // descriptor synchronously and we transfer the new handle exactly once.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            label.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let handle = CreateFileW(
            wide(path).as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        let error = io::Error::last_os_error();
        LocalFree(descriptor.cast());
        if handle == INVALID_HANDLE_VALUE {
            return Err(error);
        }
        Ok(File::from_raw_handle(handle))
    }
}

pub(super) fn unlock_installed(path: &Path, attrs: u32) -> io::Result<()> {
    let attrs = attrs & !FILE_ATTRIBUTE_READONLY;
    // SAFETY: the caller checked ownership of the file and the string is NUL-terminated.
    if unsafe {
        SetFileAttributesW(
            wide(path).as_ptr(),
            if attrs == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                attrs
            },
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    // SAFETY: both UTF-16 paths are terminated, valid until the call returns.
    if unsafe {
        MoveFileExW(
            wide(from).as_ptr(),
            wide(to).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn check_idle() -> Result<()> {
    ensure!(blocker()?.is_none(), "busy");
    Ok(())
}
#[test]
fn sees_a_running_process_via_toolhelp() -> Result<()> {
    let path = std::env::current_exe()?;
    assert_eq!(
        scan_processes(&path.file_name().unwrap().to_string_lossy())?,
        Some("game")
    );
    Ok(())
}
pub(super) fn blocker() -> Result<Option<&'static str>> {
    scan_processes("vrchat.exe")
}
fn scan_processes(game: &str) -> Result<Option<&'static str>> {
    // SAFETY: entry has the size declared by ToolHelp and the snapshot is always closed.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(handle != INVALID_HANDLE_VALUE, "processCheck");
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(handle, &mut p);
        let mut conflict = None;
        while more != 0 {
            let count = p
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(p.szExeFile.len());
            let name = String::from_utf16_lossy(&p.szExeFile[..count]).to_ascii_lowercase();
            match name.as_str() {
                name if name.eq_ignore_ascii_case(game) => {
                    conflict = Some("game");
                    break;
                }
                // Keep the exact legacy process check separate from our own product name.
                name if name.strip_prefix("vrc") == Some("videocacher.exe") => {
                    conflict = Some("legacy")
                }
                _ => (),
            }
            more = Process32NextW(handle, &mut p);
        }
        let complete = more != 0
            || std::io::Error::last_os_error().raw_os_error()
                == Some(windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES as i32);
        CloseHandle(handle);
        ensure!(complete, "processCheck");
        Ok(conflict)
    }
}
pub(super) fn trusted(path: &Path) -> bool {
    signed_by(path, "VRChat Inc")
        && version_string(&wide(path), "ProductName")
            .is_some_and(|s| s.eq_ignore_ascii_case("yt-dlp"))
}

fn signed_by(path: &Path, publisher: &str) -> bool {
    let path = wide(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut state = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: state and its file buffer outlive both WinVerifyTrust calls. Borrowed
    // provider pointers are only dereferenced before closing the verification state.
    unsafe {
        let status = WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            ptr::from_mut(&mut state).cast(),
        );
        let signed = || -> Option<String> {
            if status != 0 || state.hWVTStateData.is_null() {
                return None;
            }
            let provider = WTHelperProvDataFromStateData(state.hWVTStateData);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
            if signer.is_null() {
                return None;
            }
            let cert = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
            if cert.is_null() {
                return None;
            }
            let mut out = [0u16; 256];
            let n = CertGetNameStringW(
                cert,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                ptr::null(),
                out.as_mut_ptr(),
                out.len() as u32,
            ) as usize;
            if !(2..=out.len()).contains(&n) {
                return None;
            }
            String::from_utf16(&out[..n - 1]).ok()
        }();
        state.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            ptr::from_mut(&mut state).cast(),
        );
        signed.as_deref() == Some(publisher)
    }
}

pub(crate) fn file_version(path: &Path) -> Option<String> {
    version_string(&wide(path), "FileVersion").filter(|s| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_ ".contains(c))
    })
}

fn version_string(path: &[u16], field: &str) -> Option<String> {
    // SAFETY: version.dll returns borrowed pointers into the retained, DWORD-aligned
    // version block. Each length is checked before reading the translated string.
    unsafe {
        let len = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if !(1..=4 * 1024 * 1024).contains(&len) {
            return None;
        }
        let mut data = vec![0u32; (len as usize).div_ceil(4)];
        if GetFileVersionInfoW(path.as_ptr(), 0, len, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |field: &str| {
            let key = field.encode_utf16().chain([0]).collect::<Vec<_>>();
            let mut out = ptr::null_mut();
            let mut n = 0;
            if VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut out, &mut n) == 0
                || out.is_null()
            {
                return None;
            }
            Some((out.cast::<u16>(), n as usize))
        };
        let (table, bytes) = query(r"\VarFileInfo\Translation")?;
        if !(4..=1024).contains(&bytes) {
            return None;
        }
        let languages = std::slice::from_raw_parts(table, bytes / 2);
        // The VRChat PyInstaller resource advertises neutral 0000 / 04b0,
        // but stores its English strings under 0409 / 04b0.
        languages
            .as_chunks::<2>()
            .0
            .iter()
            .chain([&[0x0409u16, 0x04b0]])
            .find_map(|pair| {
                let key = format!(r"\StringFileInfo\{:04x}{:04x}\{field}", pair[0], pair[1]);
                let (v, n) = query(&key)?;
                (2..=64)
                    .contains(&n)
                    .then(|| String::from_utf16_lossy(std::slice::from_raw_parts(v, n - 1)))
            })
    }
}
