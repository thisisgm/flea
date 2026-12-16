//! The Columns list ground covers only the strip right of the last track.
use super::remainder_ground;
use crate::columns::{geometry::Slot, TrackRows, TrackState, TrackView};
use gpui::{div, prelude::*, Context, Hsla, TestAppContext, Window};

struct Probe {
    tracks: Vec<TrackView>,
    background: Hsla,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(remainder_ground(&self.tracks, self.background))
    }
}

fn track(slot: Slot, x: f32, width: f32) -> TrackView {
    TrackView {
        slot,
        x,
        width,
        path: String::new(),
        rows: TrackRows::Blank,
        dim: false,
        lifted: None,
        lifted_at: None,
        divider: false,
        state: TrackState::Rows,
        enabled: true,
    }
}

/// The (left, right) of each quad painted in `background`, in logical pixels, and the window width.
fn grounds(cx: &mut TestAppContext, tracks: Vec<TrackView>) -> (Vec<(f32, f32)>, f32) {
    let background = crate::palette::Theme::default().background;
    let handle = cx.add_window(|_, _| Probe { tracks, background });
    cx.update_window(handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let quads = window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background.as_solid() == Some(background))
            .map(|quad| {
                let left = quad.bounds.origin.x.as_f32() / scale;
                (left, left + quad.bounds.size.width.as_f32() / scale)
            })
            .collect();
        (quads, f32::from(window.viewport_size().width))
    })
    .unwrap()
}

#[gpui::test]
fn columns_paint_the_list_ground_right_of_the_last_track_only(cx: &mut TestAppContext) {
    let (quads, width) = grounds(
        cx,
        vec![track(Slot::Active, 0., 120.), track(Slot::Child, 120., 80.)],
    );
    assert!(width > 200., "the probe window is wider than its tracks");
    assert_eq!(quads.len(), 1, "one ground for the uncovered strip");
    assert_eq!(quads[0].0, 200.);
    assert!((quads[0].1 - width).abs() < 0.5);
}

#[gpui::test]
fn columns_paint_no_ground_when_the_tracks_reach_the_edge(cx: &mut TestAppContext) {
    let (quads, _) = grounds(cx, vec![track(Slot::Active, 0., 100_000.)]);
    assert!(quads.is_empty(), "a covered pane draws no second ground");
}

#[gpui::test]
fn columns_paint_the_whole_pane_before_any_track_is_placed(cx: &mut TestAppContext) {
    let (quads, width) = grounds(cx, Vec::new());
    assert_eq!(quads.len(), 1);
    assert_eq!(quads[0].0, 0.);
    assert!((quads[0].1 - width).abs() < 0.5);
}
