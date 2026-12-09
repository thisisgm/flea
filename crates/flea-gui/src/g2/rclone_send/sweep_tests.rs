use super::*;
use gpui::{div, prelude::*, px, Context, Render, TestAppContext, Window};

struct Bar(Rc<Sweep>);
impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::palette::Theme::default();
        div().w(px(200.)).h(px(HEIGHT)).child(SweepBar {
            sweep: Rc::clone(&self.0),
            track: theme.muted_frame,
            segment: theme.accent_frame,
        })
    }
}

fn frames(cx: &mut TestAppContext, reduce: bool) -> (Rc<Sweep>, usize) {
    cx.update(|cx| cx.set_reduce_motion(reduce));
    let sweep = Rc::new(Sweep::default());
    let handle = cx.add_window(|_, _| Bar(Rc::clone(&sweep)));
    cx.run_until_parked();
    let mut drawn = 0;
    for _ in 0..5 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        if cx
            .update_window(handle.into(), |_, window, cx| {
                window.simulate_next_frame(cx)
            })
            .unwrap()
            > 0
        {
            drawn += 1;
        }
    }
    (sweep, drawn)
}

#[gpui::test]
fn motion_off_stands_the_segment_at_the_board_share_and_asks_for_no_frame(cx: &mut TestAppContext) {
    let (sweep, _) = frames(cx, true);
    assert_eq!(
        sweep.counters.requests.get(),
        0,
        "no frame is scheduled only for motion"
    );
    assert_eq!(sweep.drawn(), (BOARD_AT, SWEEP_SHARE.min(1. - BOARD_AT)));
}

#[gpui::test]
fn motion_on_sweeps_and_asks_for_every_next_frame(cx: &mut TestAppContext) {
    let (sweep, _) = frames(cx, false);
    assert!(sweep.counters.requests.get() > 0);
}
