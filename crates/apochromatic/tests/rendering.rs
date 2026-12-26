//! Behavior shared by the vendored renderers used in the desktop build.
use iced::advanced::graphics::render_budget::{Demand, should_shrink};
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
