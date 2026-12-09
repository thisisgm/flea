//! A preview worker that exits before READY is noticed at once, in its own process so the failed start stays here.
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use flea_gui::g2::quick_look_overlay::RasterRefusal;
use std::time::{Duration, Instant};

use super::child::run_child;
use super::g2_pv1_jail::sandbox;

// Well inside the client's 10 s READY wait, which a worker socket end still open in the window runs out.
const NOTICED_WITHIN: Duration = Duration::from_secs(5);

#[test]
fn a_worker_that_dies_before_ready_is_noticed_at_once() {
    if sandbox::capable() {
        run_child("g2_pv1_jail_early_exit::worker_child", |_| {})
            .unwrap_or_else(|error| panic!("{error}"));
    }
}

#[test]
#[ignore = "run in a fresh process by a_worker_that_dies_before_ready_is_noticed_at_once"]
fn worker_child() {
    let dir = sandbox::Dir::new();
    // A real executable that exits at once: bubblewrap starts it, and its socket end closes before READY.
    jail::use_worker("/usr/bin/false".into());
    let png = dir.path("photo.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]))
        .save(&png)
        .unwrap();
    let asked = Instant::now();
    let answer = jail::decode(&png, (20, 15), Mode::First, &|| true);
    assert_eq!(answer.err(), Some(RasterRefusal::NoSandbox));
    assert!(
        asked.elapsed() < NOTICED_WITHIN,
        "a bwrap that died at start was noticed after {:?}",
        asked.elapsed()
    );
}
