use super::*;
use Status::*;
use std::cell::Cell;

fn worker() -> Decoders {
    let task = Decoders::new(&std::env::temp_dir());
    task.lock().running = true;
    task
}

fn status(task: &Decoders, codec: Codec) -> Status {
    task.lock()
        .items
        .iter()
        .find(|i| i.codec == codec)
        .unwrap()
        .status
}

#[test]
fn check_only_and_healthy_machines_never_launch_winget() {
    for (install, found) in [(false, false), (true, true)] {
        let task = worker();
        task.run(
            install,
            Duration::ZERO,
            |_| Some(found),
            |_| panic!("unexpected installation"),
        );
        task.finish();
        assert!(
            task.lock()
                .items
                .iter()
                .all(|i| i.status == if found { Ready } else { Missing })
        );
    }
}

#[test]
fn install_only_missing_public_free_extensions_and_verify() {
    let task = worker();
    let mut ids = Vec::new();
    let av1 = Cell::new(false);
    task.run(
        true,
        Duration::ZERO,
        |codec| match codec {
            Vp9 => None,
            Av1 => Some(av1.get()),
            _ => Some(false),
        },
        |id| {
            ids.push(id);
            match id {
                "9MVZQVXJBQ9V" => {
                    av1.set(true);
                    Ok(())
                }
                "9N95Q1ZZPMH4" => Err(Timeout),
                "9N5TDP8VCMHS" => Err(NoWinget),
                "9N4WGH0Z6VHQ" | "9NVJQJBDKN97" => Err(Failed),
                _ => panic!("unexpected installation"),
            }
        },
    );
    task.finish();
    assert_eq!(
        ids,
        [
            "9MVZQVXJBQ9V",
            "9N4WGH0Z6VHQ",
            "9NVJQJBDKN97",
            "9N95Q1ZZPMH4",
            "9N5TDP8VCMHS"
        ]
    );
    assert_eq!(status(&task, Vp9), Unknown);
    assert_eq!(status(&task, Av1), Ready);
    assert_eq!(status(&task, Mpeg2), Timeout);
    assert_eq!(status(&task, Vorbis), NoWinget);
    for codec in [Hevc, Ac3] {
        assert_eq!(status(&task, codec), Failed);
    }
    for codec in [H264, Aac] {
        assert_eq!(status(&task, codec), Missing);
        assert!(codec.free_extension().is_none());
    }
}

#[test]
fn skip_concurrent_fixes_and_never_report_success_on_exit_code_alone() {
    let task = worker();
    let mut av1_checks = 0;
    task.run(
        true,
        Duration::ZERO,
        |codec| match codec {
            Vp9 => Some(false),
            Av1 => {
                av1_checks += 1;
                Some(av1_checks > 1)
            }
            _ => Some(true),
        },
        |id| {
            assert_eq!(id, "9N4D0MSMP0PT");
            Ok(())
        },
    );
    task.finish();
    assert_eq!(status(&task, Vp9), Unverified);
    assert_eq!(status(&task, Av1), Ready);
}

#[test]
fn cancelling_preserves_completed_items_and_skips_rest_of_queue() {
    let task = worker();
    task.run(
        true,
        Duration::ZERO,
        |codec| Some(codec == H264),
        |id| {
            assert_eq!(id, "9N4D0MSMP0PT");
            task.cancel();
            Err(Failed)
        },
    );
    task.finish();
    assert_eq!(status(&task, Vp9), Cancelled);
    assert_eq!(status(&task, Av1), Cancelled);
    assert_eq!(status(&task, H264), Ready);
    assert_eq!(status(&task, Ac3), Cancelled);
    assert!(!task.lock().running);
    assert!(!task.lock().cancelling);
}

#[test]
fn opt_out_survives_restart_and_also_cancels_the_session() {
    let dir = std::env::temp_dir().join(format!("vrcue-codec-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let task = Decoders::new(&dir);
    assert!(task.lock().automatic);
    task.lock().running = true;
    task.set_automatic(false).unwrap();
    assert!(task.lock().cancelling);
    assert!(!Decoders::new(&dir).lock().automatic);
    std::fs::remove_file(task.disabled).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
