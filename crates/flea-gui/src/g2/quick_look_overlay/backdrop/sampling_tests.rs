use super::tests::{profile, resolve, solid};
use super::ResolvedBackdrop::Light;

#[test]
fn backdrop_coprime_sampling_sees_thin_axes_in_both_directions() {
    // The 1500px width shares a factor with the initial stride of 3.
    for vertical in [false, true] {
        let axes = profile(1500, 1500, |x, y| {
            solid(
                0,
                if (if vertical { x } else { y }) == 751 {
                    255
                } else {
                    0
                },
            )
        });
        assert_eq!(resolve(&axes, 0), Light);
    }
}

#[test]
fn backdrop_sampling_sees_transparency_in_all_diagonal_hatch_phases() {
    for phase in 0..3 {
        let hatch = profile(1502, 900, |x, y| {
            let opaque = (x as i32 - y as i32 + phase).rem_euclid(3) == 0;
            solid(0, if opaque { 255 } else { 0 })
        });
        assert!(!hatch.opaque, "opaque hatch at phase {phase}");
        assert_eq!(resolve(&hatch, 0), Light, "hatch at phase {phase}");
    }
}
