//! Accept only a boolean from YouTube's public page header. An identity
//! provider redirect or a window close alone never counts as success.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::oneshot;
const CHECK: &str = include_str!("signed-in.js");

static VERIFIED: AtomicBool = AtomicBool::new(false);
pub fn signed_in() -> bool {
    VERIFIED.load(Ordering::Relaxed)
}
thread_local! {
    static CHECK_PAGE: RefCell<Option<WebView>> = const {RefCell::new(None)};
}

fn clear_probe() {
    drop(CHECK_PAGE.with(|slot| slot.take()));
}

// When the accounts page is stuck completing its redirect, look at the
// YouTube home page in the very same WebView2 environment. Never reload or
// navigate away from an in-progress password or two-step verification form.
fn probe(window: &Window) -> Result<WebView> {
    let env = PAGE
        .with_borrow(|slot| slot.as_ref().map(WebViewExtWindows::environment))
        .ok_or_else(|| anyhow::anyhow!("Window closed"))?;
    let page = restricted(WebViewBuilder::new().with_environment(env))
        .with_visible(false)
        .with_focused(false)
        .with_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(0, 0).into(),
            size: wry::dpi::LogicalSize::new(860, 720).into(),
        })
        .with_navigation_handler(|url| is_youtube(&url))
        .build_as_child(window)?;
    harden(&page)?;
    page.load_url(HOME)?;
    Ok(page)
}
fn is_youtube(url: &str) -> bool {
    matches!(site(url), Some("www.youtube.com" | "youtube.com"))
}

fn inspect(page: &WebView, reply: oneshot::Sender<bool>) {
    if !page.url().is_ok_and(|url| is_youtube(&url)) {
        return;
    }
    let pending = Cell::new(Some(reply));
    let _ = page.evaluate_script_with_callback(CHECK, move |answer| {
        if let Some(tx) = pending.take() {
            let _ = tx.send(answer == "true");
        }
    });
}

#[derive(Default)]
struct Progress {
    domain: Option<&'static str>,
    ticks: u32,
    attempts: u8,
    probing: bool,
    crossed: bool,
}

#[derive(PartialEq, Debug)]
enum Step {
    Main,
    Wait,
    StartProbe,
    Probe,
    StopProbe,
}

impl Progress {
    fn next(&mut self, current: Option<&'static str>) -> Step {
        if current != self.domain {
            self.domain = current;
            self.ticks = 0;
            if matches!(
                current,
                Some("accounts.google.com" | "accounts.youtube.com")
            ) {
                self.crossed = true;
            }
            if self.probing {
                self.probing = false;
                return Step::StopProbe;
            }
        }
        self.ticks = self.ticks.saturating_add(1);
        // Brief, bounded checks, only after visiting the accounts flow.
        if self.crossed && self.attempts < 3 && matches!(self.ticks, 10 | 35 | 80) {
            self.probing = true;
            self.attempts += 1;
            return Step::StartProbe;
        }
        if self.probing {
            if matches!(self.ticks, 20 | 45 | 90) {
                self.probing = false;
                return Step::StopProbe;
            }
            return Step::Probe;
        }
        if matches!(current, Some("www.youtube.com" | "youtube.com")) {
            Step::Main
        } else {
            Step::Wait
        }
    }
}

pub(super) fn start(window: &Window, manage: bool) {
    VERIFIED.store(false, Ordering::Relaxed);
    if manage {
        return;
    }
    let active = Arc::new(AtomicBool::new(true));
    let live = active.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            live.store(false, Ordering::Relaxed);
            clear_probe();
        }
    });
    let child = window.clone();
    tauri::async_runtime::spawn(async move {
        let mut progress = Progress::default();
        let mut consecutive = 0;
        while active.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(900)).await;
            if !active.load(Ordering::Relaxed) {
                break;
            }
            let win = child.clone();
            let live = active.clone();
            let (send, receive) = oneshot::channel();
            let (state_tx, state_rx) = oneshot::channel();
            if child
                .run_on_main_thread(move || {
                    if !live.load(Ordering::Relaxed) {
                        return;
                    }
                    let step = progress.next(SITE.get());
                    let _ = state_tx.send(progress);
                    match step {
                        Step::Wait => {}
                        Step::Main => PAGE.with_borrow(|p| {
                            if let Some(view) = p {
                                inspect(view, send)
                            }
                        }),
                        Step::StartProbe => {
                            if let Ok(view) = probe(&win)
                                && live.load(Ordering::Relaxed)
                            {
                                CHECK_PAGE.with(|slot| slot.replace(Some(view)));
                            }
                        }
                        Step::Probe => CHECK_PAGE.with_borrow(|p| {
                            if let Some(view) = p {
                                inspect(view, send)
                            }
                        }),
                        Step::StopProbe => clear_probe(),
                    }
                })
                .is_err()
            {
                break;
            }
            let Ok(next) = state_rx.await else { break };
            progress = next;
            let seen = matches!(
                tokio::time::timeout(Duration::from_secs(2), receive).await,
                Ok(Ok(true))
            );
            consecutive = if seen { consecutive + 1 } else { 0 };
            if consecutive >= 2 && active.load(Ordering::Relaxed) {
                if !session::connected(child.app_handle()).await {
                    let _ = child.set_title(text::youtube_sync_failed());
                    break;
                }
                VERIFIED.store(true, Ordering::Relaxed);
                let _ = child.set_title(text::youtube_window_done());
                tokio::time::sleep(Duration::from_millis(850)).await;
                if active.load(Ordering::Relaxed) {
                    let _ = child.close();
                }
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_fallback_only_after_account_flow() {
        let mut p = Progress::default();
        for _ in 0..100 {
            assert_eq!(p.next(Some("www.youtube.com")), Step::Main);
        }
        let steps: Vec<_> = (0..180)
            .map(|_| p.next(Some("accounts.google.com")))
            .collect();
        assert_eq!(steps.iter().filter(|s| **s == Step::StartProbe).count(), 3);
        assert_eq!(steps.iter().filter(|s| **s == Step::StopProbe).count(), 3);
        assert!(!steps.contains(&Step::Main));
        assert_eq!(p.next(Some("www.youtube.com")), Step::Main);
        assert!(!is_youtube("https://accounts.google.com/"));
    }
    #[test]
    fn navigation_releases_the_check_page() {
        let mut p = Progress::default();
        for _ in 0..10 {
            p.next(Some("accounts.youtube.com"));
        }
        assert_eq!(p.next(Some("www.youtube.com")), Step::StopProbe);
        assert_eq!(p.next(Some("www.youtube.com")), Step::Main);
    }
}
