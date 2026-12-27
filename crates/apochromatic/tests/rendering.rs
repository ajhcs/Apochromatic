//! Behavior shared by the vendored renderers used in the desktop build.
use iced::advanced::graphics::render_budget::{Demand, Pace, should_shrink};
use std::time::{Duration, Instant};

fn frame(demand: &mut Demand, start: Instant, cost_ms: u64) -> Instant {
    let end = start + Duration::from_millis(cost_ms);
    demand.record(start, end);
    end
}

#[test]
fn sustained_cost_is_per_window_and_expires_at_idle() {
    let mut slow = Demand::default();
    let mut now = Instant::now();
    for _ in 0..4 {
        assert!(!slow.ready(now));
        now = frame(&mut slow, now, 8) + Duration::from_millis(8);
    }
    assert!(slow.ready(now));
    assert!(!Demand::default().ready(now));
    now += Duration::from_millis(100);
    assert!(!slow.ready(now));
    now = frame(&mut slow, now, 15);
    assert!(!slow.ready(now));
}

#[test]
fn one_off_paints_and_fast_redraws_do_not_load_the_driver() {
    let mut demand = Demand::default();
    let mut now = Instant::now();
    for cost in [80, 7, 9, 9, 9, 1, 7, 7, 7, 7] {
        now = frame(&mut demand, now, cost);
        assert!(!demand.ready(now));
    }
}

#[test]
fn a_frame_that_changes_nothing_does_not_reset_the_count() {
    let mut demand = Demand::default();
    let mut now = Instant::now();
    for cost in [9, 0, 9, 0, 0, 9, 0, 9] {
        assert!(!demand.ready(now));
        let start = now;
        now = start + Duration::from_millis(cost);
        assert_eq!(demand.record(start, now), cost == 9);
    }
    assert!(demand.ready(now));
}

#[test]
fn software_animations_keep_to_the_display() {
    let refresh = Duration::from_millis(6);
    let start = Instant::now();
    let (mut pace, mut now, mut frames) = (Pace::default(), start, 0);
    // The few frames of a document that opens are not held up.
    for _ in 0..6 {
        now += Duration::from_micros(200);
        assert_eq!(pace.after(now, refresh), Duration::ZERO);
    }
    while now < start + Duration::from_millis(600) {
        now += Duration::from_micros(200);
        now += pace.after(now, refresh);
        frames += 1;
    }
    assert!((99..=101).contains(&frames), "{frames} frames");
    // One on its own, and frames slower than the display, wait for nothing.
    for _ in 0..3 {
        now += Duration::from_millis(20);
        assert_eq!(pace.after(now, refresh), Duration::ZERO);
    }
}

#[test]
fn reclaim_large_allocations_without_churn_on_small_resizes() {
    let large = 1408 * 928;
    let normal = 1024 * 592;
    assert!(should_shrink(large, normal));
    assert!(!should_shrink(large, 1280 * 800));
    assert!(!should_shrink(normal, large));
    assert!(!should_shrink(normal, normal));
    assert!(!should_shrink(320 * 240, 100 * 100));
    assert!(!should_shrink(large, 0));
    assert!(should_shrink(u64::MAX, normal));
}

#[cfg(target_os = "linux")]
mod linux {
    use iced::advanced::graphics::render_budget::hardware_possible;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn no_device_or_unrelated_nodes_do_not_start_the_driver() {
        let dev = tempfile::tempdir().unwrap();
        assert!(!hardware_possible(dev.path()));
        let dri = dev.path().join("dri");
        fs::create_dir(&dri).unwrap();
        for name in [
            "renderD",
            "renderD1.bak",
            "card",
            "card0-HDMI-A-1",
            "controlD64",
        ] {
            fs::write(dri.join(name), []).unwrap();
        }
        fs::write(dev.path().join("nvidiactl"), []).unwrap();
        assert!(!hardware_possible(dev.path()));
    }

    #[test]
    fn read_only_device_does_not_hide_an_accessible_second_gpu() {
        let dev = tempfile::tempdir().unwrap();
        let dri = dev.path().join("dri");
        fs::create_dir(&dri).unwrap();
        let first = dri.join("renderD128");
        fs::write(&first, []).unwrap();
        fs::set_permissions(&first, Permissions::from_mode(0o400)).unwrap();
        // A privileged test runner may have DAC override.
        if fs::OpenOptions::new().write(true).open(&first).is_err() {
            assert!(!hardware_possible(dev.path()));
        }
        fs::write(dri.join("renderD130"), []).unwrap();
        assert!(hardware_possible(dev.path()));
    }

    #[test]
    fn primary_and_non_drm_device_paths_allow_normal_validation() {
        for name in ["dri/card0", "nvidia1", "dxg", "mali0", "kgsl-3d0"] {
            let dev = tempfile::tempdir().unwrap();
            fs::create_dir(dev.path().join("dri")).unwrap();
            fs::write(dev.path().join(name), []).unwrap();
            assert!(hardware_possible(dev.path()), "{name}");
        }
    }

    #[test]
    fn inconclusive_enumeration_defers_to_the_driver() {
        let dev = tempfile::tempdir().unwrap();
        // ENOTDIR is a scan error distinct from an absent directory.
        fs::write(dev.path().join("dri"), []).unwrap();
        assert!(hardware_possible(dev.path()));
    }
}
