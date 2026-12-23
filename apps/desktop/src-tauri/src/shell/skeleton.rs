//! Short-lived native paint handler for the interval before WebView2 can draw.
//! No timer, bitmap cache or extra window survives the first page load.
use tauri::{Window, window::Color};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{GetClientRect, WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT, WM_SIZE},
    },
};

pub(super) fn background(dark: bool) -> Color {
    if dark {
        Color(17, 21, 28, 255)
    } else {
        Color(255, 255, 255, 255)
    }
}

pub(super) fn show(window: &Window, dark: bool) -> tauri::Result<()> {
    let frame = window.clone();
    window.run_on_main_thread(move || {
        if let Ok(hwnd) = frame.hwnd() {
            // SAFETY: subclassing runs on the window thread. The only
            // reference data is a boolean, never a borrowed Rust pointer.
            unsafe { SetWindowSubclass(hwnd.0, Some(paint), 1, dark as usize) };
        }
    })?;
    window.show()?;
    window.set_focus()?;
    // WM_PAINT normally waits until the message queue is empty. Force the
    // first paint ahead of the queued WebView2 creation, even on a busy UI.
    let frame = window.clone();
    window.run_on_main_thread(move || {
        if let Ok(hwnd) = frame.hwnd() {
            // SAFETY: the live top-level window belongs to this UI thread.
            unsafe { UpdateWindow(hwnd.0) };
        }
    })
}

pub(super) fn remove(window: &Window) -> tauri::Result<()> {
    let frame = window.clone();
    window.run_on_main_thread(move || {
        if let Ok(hwnd) = frame.hwnd() {
            // SAFETY: same thread and callback pair as show.
            unsafe { RemoveWindowSubclass(hwnd.0, Some(paint), 1) };
        }
    })
}

unsafe extern "system" fn paint(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    dark: usize,
) -> LRESULT {
    // SAFETY: Windows calls this with the live frame. Every BeginPaint is
    // paired with EndPaint and the DC is used only inside this callback.
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut bounds = RECT::default();
                if !dc.is_null() && GetClientRect(hwnd, &mut bounds) != 0 {
                    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
                    draw(dc, bounds, scale, dark != 0);
                }
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_SIZE => {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(paint), id);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

fn draw(dc: HDC, bounds: RECT, scale: f32, dark: bool) {
    let width = bounds.right as f32 / scale;
    let height = bounds.bottom as f32 / scale;
    let edge = if width <= 1100. {
        25.
    } else {
        (width * 0.045).min(84.)
    };
    let left = (width - 1600.).max(0.) / 2. + edge;
    let right = width - left;
    let narrow = width <= 895.;
    let top = if narrow { 98. } else { 66. };
    let px = |n: f32| (n * scale).round() as i32;
    let Color(r, g, b, _) = background(dark);
    // SAFETY: the paint DC is live, stock objects are borrowed, and its
    // original state is restored before returning to the window procedure.
    unsafe {
        let state = SaveDC(dc);
        let brush = GetStockObject(DC_BRUSH);
        SelectObject(dc, brush);
        SelectObject(dc, GetStockObject(NULL_PEN));
        SetDCBrushColor(dc, u32::from_le_bytes([r, g, b, 0]));
        FillRect(dc, &bounds, brush);
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            let d = px(h.min(12.));
            RoundRect(dc, px(x), px(y), px(x + w), px(y + h), d, d);
        };
        let line = if dark { 0x42342a } else { 0xf1e9e4 };
        SetDCBrushColor(dc, line);
        bar(left, 21., 114., 23.);
        for i in 0..6 {
            if narrow {
                bar(left + (right - left - 59.) * i as f32 / 5., 66., 59., 13.);
            } else {
                bar(left + 163. + i as f32 * 85., 26., 59., 13.);
            }
        }
        bar(right - 115., 26., 115., 13.);
        bar(0., top - 1., width, 1.);
        bar(left, top + 28., 84., 13.);
        bar(left, top + 55., 132., 34.);
        bar(left + 218., top + 28., 116., 13.);
        bar(left + 218., top + 55., right - left - 380., 12.);
        bar(left + 218., top + 82., (right - left) * 0.36, 10.);
        bar(right - 126., top + 42., 126., 39.);
        bar(left, top + 125., right - left, 1.);
        bar(left, top + 152., 212., 18.);
        bar(right - 188., top + 142., 188., 36.);
        let chart = (height * 0.22).clamp(145., 255.);
        SetDCBrushColor(dc, if dark { 0x30231c } else { 0xfaf6f3 });
        bar(left, top + 195., right - left, chart);
        let tasks = top + 242. + chart;
        SetDCBrushColor(dc, line);
        bar(left, tasks + 9., 148., 20.);
        bar(right - 222., tasks, 222., 39.);
        for i in 0..4 {
            let y = tasks + 71. + i as f32 * 53.;
            if y + 30. > height - 48. {
                break;
            }
            bar(left, y, 42., 30.);
            bar(left + 60., y + 8., (right - left) * 0.28, 14.);
            bar(left + (right - left) * 0.52, y + 9., 94., 12.);
            bar(right - 107., y + 9., 107., 12.);
        }
        RestoreDC(dc, state);
    }
}
