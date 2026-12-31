//! Desktop/tray maintenance. Keep first-run, upgrades and explicit opt-outs
//! on one path. No privilege prompts at startup.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use vrcue_bridge::{install::Game, integration};
use vrcue_runtime::{Client, Op};

const BRIDGE_PIN: Option<&str> = option_env!("VRCUE_BRIDGE_PIN");
const HOST_PIN: Option<&str> = option_env!("VRCUE_HOST_PIN");
static STATE: Mutex<&'static str> = Mutex::new("checking");

pub fn state() -> &'static str {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn issue(event: &str) -> bool {
    matches!(
        event,
        "review" | "approval" | "deferred" | "package" | "proxy"
    )
}

pub async fn maintain(client: &Client) {
    let mut stamp = String::new();
    let mut pending = true;
    let mut retry = Instant::now();
    let mut full = Instant::now();
    let mut last = "";
    let mut failures = 0u8;
    let mut blocked = false;
    let mut poll = tokio::time::interval(Duration::from_secs(2));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        poll.tick().await;
        // The game can close without changing the resolver's metadata. Do not
        // wait for another file event or the periodic full scan in that case.
        let busy = Game::blocker().is_some();
        if blocked && !busy {
            pending = true;
            retry = Instant::now();
        }
        blocked = busy;
        let current = crate::commands::bridge_stamp();
        if current != stamp {
            stamp = current;
            pending = true;
            retry = Instant::now();
            // The first pass runs immediately. For subsequent changes wait
            // until the installer has stopped writing the files.
            if !last.is_empty() {
                continue;
            }
        }
        let now = Instant::now();
        if now < retry {
            continue;
        }
        let inspect = pending || now >= full;
        let root = client.paths.root.clone();
        let event = tokio::task::spawn_blocking(move || {
            let game = Game::current()?;
            integration::reconcile(&game, &root, inspect, BRIDGE_PIN.zip(HOST_PIN))
        })
        .await;
        let event = match event {
            Ok(Ok(e)) => e,
            Ok(Err(e)) => match e.to_string().as_str() {
                // A manual change owns the integration lock for a moment.
                // Retry quietly without reporting a game/maintenance pause.
                "busy" => {
                    pending = true;
                    retry = now + Duration::from_secs(2);
                    continue;
                }
                "package" => "package",
                "proxy" => "proxy",
                _ => "deferred",
            },
            Err(_) => "deferred",
        };
        pending = issue(event) || matches!(event, "waiting" | "missing");
        if inspect && !pending {
            full = now + Duration::from_secs(180);
        }
        retry = now
            + Duration::from_secs(match event {
                "updating" | "waiting" => 2,
                "off" | "review" | "approval" | "missing" => 30,
                "deferred" => 8,
                _ => 10,
            });
        // Do not surface transient file contention or a single failed check
        // as a persistent warning.
        if event == "deferred" {
            failures = failures.saturating_add(1);
            if failures < 3 {
                continue;
            }
        } else {
            failures = 0;
        }
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = event;
        let notify = if matches!(
            event,
            "connected" | "upgraded" | "reconnected" | "direct" | "resumed" | "updated"
        ) || (event != last && (issue(event) || event == "waiting"))
        {
            Some(event)
        } else if issue(last) && matches!(event, "idle" | "off") {
            Some("recovered")
        } else {
            None
        };
        if let Some(key) = notify {
            let _ = client.call::<()>(Op::Integration(key.into())).await;
        }
        last = event;
    }
}
