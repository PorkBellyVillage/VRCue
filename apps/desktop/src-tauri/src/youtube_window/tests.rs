use super::*;
// Exercise the real async settings command on a separate event loop.
// Run explicitly with an offline test profile, never an actual account.
#[test]
#[ignore = "requires an interactive Windows desktop and offline WebView2"]
fn owned_window_lifecycle() {
    let options = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
    assert!(options.contains("MAP * ~NOTFOUND") && options.contains("--no-proxy-server"));
    let app = tauri::Builder::default()
        .any_thread()
        .build(tauri::generate_context!())
        .unwrap();
    let result = app.run_return(|owner, event| {
        if !matches!(event, tauri::RunEvent::Ready) {
            return;
        }
        let owner = owner.clone();
        // Keep the event loop alive after the last visible window closes.
        let _sentinel = WindowBuilder::new(&owner, "sentinel")
            .visible(false)
            .build()
            .unwrap();
        let root = std::env::current_exe()
            .unwrap()
            .with_file_name("test-web-main");
        let main = tauri::WebviewWindowBuilder::new(
            &owner,
            "main",
            tauri::WebviewUrl::External("about:blank".parse().unwrap()),
        )
        .visible(false)
        .data_directory(root)
        .build()
        .unwrap();
        let deadline = owner.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(22));
            deadline.exit(1);
        });
        tauri::async_runtime::spawn(async move {
            let open = || open_youtube_window(owner.clone(), main.clone(), None);
            open().await.unwrap();
            let child = owner.get_window(LABEL).unwrap();
            assert!(owner.get_webview_window(LABEL).is_none());
            open().await.unwrap();
            assert_eq!(
                owner.get_window(LABEL).unwrap().hwnd().unwrap(),
                child.hwnd().unwrap()
            );
            child.close().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(450));
            assert!(owner.get_window(LABEL).is_none());
            open().await.unwrap();
            main.destroy().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(450));
            assert!(owner.get_window(LABEL).is_none());
            let done = owner.clone();
            owner
                .run_on_main_thread(move || {
                    assert!(PAGE.with(|slot| slot.borrow().is_none()));
                    done.exit(0);
                })
                .unwrap();
        });
    });
    assert_eq!(result, 0);
}

#[test]
fn youtube_and_account_navigation_only() {
    for target in [
        HOME,
        "https://www.youtube.com/signin",
        "https://accounts.google.com/v3/signin/identifier",
        "https://accounts.youtube.com/accounts/SetSID",
        "https://consent.youtube.com/",
        "https://consent.google.com/",
    ] {
        assert!(site(target).is_some());
    }
}
#[test]
fn block_local_content_other_origins_and_lookalikes() {
    for target in [
        "http://www.youtube.com/",
        "file:///C:/test",
        "https://accounts.google.com.evil.example/",
        "https://evil.example/accounts.google.com",
        "https://accounts.google.com@evil.example/",
        "https://evil.example@www.youtube.com/",
        "https://www.youtube.com:8443/",
        "https://www.youtube.com./",
        "https://localhost.youtube.com/",
        "https://tauri.localhost/",
        "tauri://localhost/",
        "https://127.0.0.1:17860/",
        "data:text/html,hi",
        "javascript:void(0)",
        "about:blank",
        "ms-settings:",
    ] {
        assert!(site(target).is_none(), "{target}");
    }
}
#[test]
fn caption_uses_only_the_known_host() {
    SITE.set(site("https://accounts.google.com/example?key=private#more"));
    let caption = title();
    SITE.set(None);
    assert!(caption.ends_with("accounts.google.com"));
    assert!(!caption.contains("example"));
    assert!(!caption.contains("private"));
}

#[test]
#[ignore = "requires an offline Windows WebView2 test process"]
fn own_profile_cookie_api() {
    let args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
    assert!(args.contains("MAP * ~NOTFOUND") && args.contains("--no-proxy-server"));
    let app = tauri::Builder::default()
        .any_thread()
        .build(tauri::generate_context!())
        .unwrap();
    let result = app.run_return(|owner, event| {
        if !matches!(event, tauri::RunEvent::Ready) {
            return;
        }
        let owner = owner.clone();
        let _keep = WindowBuilder::new(&owner, "sentinel")
            .visible(false)
            .build()
            .unwrap();
        let root = std::env::current_exe()
            .unwrap()
            .with_file_name("Data")
            .join("YouTubeWebView");
        std::fs::create_dir_all(root).unwrap();
        session::seed_fixture(&owner);
        let deadline = owner.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(20));
            deadline.exit(1);
        });
        tauri::async_runtime::spawn(async move {
            let raw = session::read(&owner, false).await.unwrap();
            assert!(raw.contains("\tSID\tfixture-native"));
            assert!(raw.contains("#HttpOnly_.youtube.com"));
            assert!(!raw.contains("fixture-google"));
            assert!(!raw.contains("fixture-other"));
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            assert!(
                !owner
                    .windows()
                    .keys()
                    .any(|label| label.starts_with("youtube-sync"))
            );
            owner.exit(0);
        });
    });
    assert_eq!(result, 0);
}
