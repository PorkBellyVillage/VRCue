use super::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Instant,
};
use tauri::{LogicalSize, RunEvent};
use vrcue_core::model::Preferences;
use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};

// Use a real renderer, but no single-instance plugin, storage client or live
// tray. A slow or broken page must never conceal the native window.
#[test]
#[ignore = "requires an interactive Windows desktop and offline WebView2"]
fn skeleton_before_navigation_and_reopen() {
    let options = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
    assert!(options.contains("MAP * ~NOTFOUND") && options.contains("--no-proxy-server"));
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().to_owned();
    let (observed, frames) = mpsc::channel();
    let cancel_first = AtomicBool::new(true);
    let app = tauri::Builder::default()
        .any_thread()
        .on_page_load(move |view, page| {
            if page.event() != PageLoadEvent::Started {
                return;
            }
            let frame = view.window();
            if cancel_first.swap(false, Ordering::Relaxed) {
                frame.close().unwrap();
                return;
            }
            let hwnd = frame.hwnd().unwrap().0;
            let scale = frame.scale_factor().unwrap();
            let px = |v: f64| (v * scale).round() as i32;
            // SAFETY: sample only the test frame on its owning thread.
            let colors = unsafe {
                let dc = GetDC(hwnd);
                let result = (
                    GetPixel(dc, px(10.), px(10.)),
                    GetPixel(dc, px(100.), px(32.)),
                );
                ReleaseDC(hwnd, dc);
                result
            };
            let _ = observed.send((
                frame.is_visible().unwrap(),
                view.position().unwrap().y,
                colors,
            ));
        })
        .build(tauri::generate_context!())
        .unwrap();
    let owner = app.handle().clone();
    let worker = thread::spawn(move || {
        let deadline = owner.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(30));
            deadline.exit(1);
        });
        open_main(&owner, path.clone(), &Preferences::default()).unwrap();
        assert!(owner.get_window("main").is_none());
        assert!(owner.get_webview("main").is_none());
        for (theme, colors) in [
            ("dark", (0x1c1511, 0x42342a)),
            ("light", (0xffffff, 0xf1e9e4)),
        ] {
            let prefs = Preferences {
                theme: theme.into(),
                ..Default::default()
            };
            let start = Instant::now();
            open_main(&owner, path.clone(), &prefs).unwrap();
            let (visible, offset, pixels) = frames.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(visible && offset > 0);
            assert_eq!(pixels, colors);
            let window = owner.get_window("main").unwrap();
            let view = owner.get_webview("main").unwrap();
            assert!(owner.get_webview_window("main").is_some());
            // Repeated activations should only focus the existing frame.
            open(&owner).unwrap();
            open(&owner).unwrap();
            assert_eq!(
                owner.get_window("main").unwrap().hwnd().unwrap(),
                window.hwnd().unwrap()
            );
            assert_eq!(view.position().unwrap(), PhysicalPosition::new(0, 0));
            eprintln!("{theme} page loaded in {:?}", start.elapsed());
            window.set_size(LogicalSize::new(930., 630.)).unwrap();
            thread::sleep(Duration::from_millis(250));
            assert_eq!(view.size().unwrap(), window.inner_size().unwrap());
            window.close().unwrap();
            while owner.get_window("main").is_some() || owner.get_webview("main").is_some() {
                thread::sleep(Duration::from_millis(20));
            }
        }
        owner.exit(0);
    });
    let code = app.run_return(|_, event| {
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            api.prevent_exit();
        }
    });
    assert_eq!(code, 0);
    worker.join().unwrap();
}
