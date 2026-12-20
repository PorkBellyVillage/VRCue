use anyhow::{Result, ensure};
use std::{path::Path, process::Command};
use vrcue_core::i18n::text;

#[cfg(windows)]
pub fn open_youtube_login() -> Result<()> {
    open_url("https://www.youtube.com/signin")
}

#[cfg(windows)]
pub(crate) fn open_url(address: &str) -> Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let url = address.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: the UTF-16 URL is fixed and terminated, the shell borrows it only
    // for the duration of this call. No parameters or user input are forwarded.
    let status = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    ensure!((status as usize) > 32, text::browser_start());
    Ok(())
}

pub fn open(dir: &Path) -> Result<()> {
    ensure!(dir.is_absolute() && dir.is_dir(), text::folder_open());
    let exe = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("explorer.exe");
    Command::new(exe).arg(dir).spawn()?;
    Ok(())
}

#[cfg(windows)]
pub fn startup(enabled: bool) -> Result<()> {
    use winreg::{RegKey, enums::*};
    let (run, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
    if enabled {
        let exe = std::env::current_exe()?;
        run.set_value("VRCue", &format!("\"{}\" --tray", exe.display()))?;
    } else {
        match run.delete_value("VRCue") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
#[cfg(not(windows))]
pub fn startup(_: bool) -> Result<()> {
    anyhow::bail!(text::windows_required())
}

pub fn fatal(message: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        let msg = message.encode_utf16().chain([0]).collect::<Vec<_>>();
        let title = "VRCue".encode_utf16().chain([0]).collect::<Vec<_>>();
        MessageBoxW(
            std::ptr::null_mut(),
            msg.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }
    #[cfg(not(windows))]
    eprintln!("{message}");
}

/// DWM returns 0xAARRGGBB. WebView2's CSS AccentColor may use a browser
/// default, so ask the current desktop directly when this option is enabled.
#[tauri::command]
pub fn system_accent() -> Option<String> {
    #[cfg(windows)]
    {
        let mut argb = 0;
        let mut opaque = 0;
        // SAFETY: both out parameters point to live, writable DWORD/BOOL values.
        let result = unsafe {
            windows_sys::Win32::Graphics::Dwm::DwmGetColorizationColor(&mut argb, &mut opaque)
        };
        if result >= 0 {
            return Some(format!("#{:06x}", argb & 0x00ff_ffff));
        }
    }
    None
}

/// Windows UI language (not regional number/date preferences or WebView defaults).
pub fn system_language() -> &'static str {
    static CODE: std::sync::LazyLock<&'static str> = std::sync::LazyLock::new(|| {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
            let mut buffer = [0u16; 85];
            // SAFETY: LCIDToLocaleName writes at most buffer.len() wide chars
            // including the terminator. LANGID with SORT_DEFAULT is an LCID.
            let n = unsafe {
                LCIDToLocaleName(
                    u32::from(GetUserDefaultUILanguage()),
                    buffer.as_mut_ptr(),
                    buffer.len() as i32,
                    0,
                )
            };
            if n > 1 {
                let tag = String::from_utf16_lossy(&buffer[..n as usize - 1]);
                return vrcue_core::i18n::resolve("auto", &tag);
            }
        }
        vrcue_core::i18n::FALLBACK
    });
    *CODE
}
