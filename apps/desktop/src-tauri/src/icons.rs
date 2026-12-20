//! Windows uses separate images for the caption, taskbar and notification area.
//! The EXE contains a multi-resolution ICO. Ask for the actual display pixels
//! rather than letting the shell derive a taskbar icon from a caption bitmap.
use std::sync::Mutex;
use tauri::{WebviewWindow, WindowEvent, image::Image};
use windows_sys::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::GetDpiForSystem, WindowsAndMessaging::*},
};

struct Icon(isize);
impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: LoadImageW without LR_SHARED returns a private handle. Only
        // our replacements are owned here. Tao retains its own original icon.
        unsafe {
            DestroyIcon(self.0 as _);
        }
    }
}

fn pixels(logical: u32, scale: f64) -> i32 {
    (logical as f64 * scale).round().clamp(16., 256.) as i32
}

fn apply(hwnd: isize, scale: f64, icons: &mut [Option<Icon>; 2]) {
    // SAFETY: the module handle refers to this executable. Tauri embeds the
    // app's RT_GROUP_ICON with the standard Windows resource ID 32512.
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    if module.is_null() {
        return;
    }
    for (kind, logical) in [(ICON_SMALL, 16), (ICON_BIG, 24)] {
        let size = pixels(logical, scale);
        // SAFETY: IDI_APPLICATION is an integer resource ID, not a string.
        let handle = unsafe { LoadImageW(module, IDI_APPLICATION, IMAGE_ICON, size, size, 0) };
        if !handle.is_null() {
            // SAFETY: the handle belongs to this live window, updated either
            // during creation or from its own scale-factor callback.
            unsafe {
                SendMessageW(hwnd as _, WM_SETICON, kind as _, handle as _);
            }
            icons[kind as usize] = Some(Icon(handle as _));
        }
    }
}

pub fn install(window: &WebviewWindow) -> tauri::Result<()> {
    let hwnd = window.hwnd()?.0 as isize;
    let mut icons = [None, None];
    apply(hwnd, window.scale_factor()?, &mut icons);
    let icons = Mutex::new(icons);
    window.on_window_event(move |event| {
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event
            && let Ok(mut current) = icons.lock()
        {
            apply(hwnd, *scale_factor, &mut current);
        }
    });
    Ok(())
}

pub fn tray() -> Option<Image<'static>> {
    // SAFETY: GetDpiForSystem takes no pointers and returns the system DPI.
    let size = pixels(16, unsafe { GetDpiForSystem() } as f64 / 96.) as u32;
    let ico = ico::IconDir::read(std::io::Cursor::new(include_bytes!("../icons/icon.ico"))).ok()?;
    let image = ico
        .entries()
        .iter()
        .min_by_key(|e| e.width().abs_diff(size))?
        .decode()
        .ok()?;
    Some(Image::new_owned(
        image.rgba_data().to_vec(),
        image.width(),
        image.height(),
    ))
}
