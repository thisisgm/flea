//! The preview worker outlives the thread that first asked for it, in its own process so no other test starts it first.
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use std::path::PathBuf;
use std::time::Duration;

// The jail suite's fixtures; this suite takes the probe and the directory.
#[allow(dead_code)]
#[path = "g2_pv1_jail/sandbox.rs"]
mod sandbox;

#[test]
fn a_worker_outlives_the_thread_that_asked_for_it() {
    if !sandbox::capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = sandbox::Dir::new();
    let png = dir.path("small.png");
    image::RgbaImage::from_pixel(40, 30, image::Rgba([10, 20, 30, 255]))
        .save(&png)
        .unwrap();
    // A worker tied to its asking thread dies with it, and the third death in a minute stops the session.
    for round in 0..5 {
        let path = png.clone();
        let answer = std::thread::spawn(move || {
            jail::decode(&path, (20, 15), Mode::First, &|| true).map(|image| {
                (
                    image.frame_count(),
                    image.size(0).width.0,
                    image.size(0).height.0,
                )
            })
        })
        .join()
        .unwrap();
        assert_eq!(answer, Ok((1, 20, 15)), "round {round}");
        std::thread::sleep(Duration::from_millis(100));
    }
}
