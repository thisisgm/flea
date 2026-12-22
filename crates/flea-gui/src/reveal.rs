//! The first frame shows the final reveal state.
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Frame {
    pub opacity: f32,
    pub visible: bool,
}

#[derive(Default)]
pub(crate) struct Reveal(Frame);

impl Reveal {
    #[cfg(test)]
    pub fn drawn(&self) -> Frame {
        self.0
    }

    pub fn sample(&mut self, shown: bool, _: Instant, _: bool) -> Frame {
        self.0 = Frame {
            opacity: if shown { 1. } else { 0. },
            visible: shown,
        };
        self.0
    }
}

#[test]
fn reveal_opens_closes_and_reopens_on_frame_one_in_both_motion_modes() {
    let now = Instant::now();
    for reduced in [false, true] {
        let mut reveal = Reveal::default();
        for shown in [true, false, true] {
            let frame = reveal.sample(shown, now, reduced);
            assert_eq!(frame, reveal.drawn());
            assert_eq!(frame.opacity, if shown { 1. } else { 0. });
            assert_eq!(frame.visible, shown);
        }
    }
}
