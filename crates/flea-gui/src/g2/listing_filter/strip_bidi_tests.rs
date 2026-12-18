use super::*;
use gpui::{div, prelude::*, Context, Render};

struct Strip(Rc<RefCell<StripState>>);

impl Render for Strip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(StripElement::for_pane(self.0.clone()))
    }
}

#[gpui::test]
fn filter_summary_elides_the_logical_end_of_rtl_text(cx: &mut gpui::TestAppContext) {
    let summary = "\u{05e9}\u{05dc}\u{05d5}\u{05dd} 42 ".repeat(20);
    let (strip, cx) = cx.add_window_view(|_, _| {
        let mut state = StripState::new(Typeface::omarchy_default());
        state.text.summary = summary.clone().into();
        state.text.way_out = "Escape".into();
        Strip(Rc::new(RefCell::new(state)))
    });
    cx.simulate_resize(size(px(320.), px(100.)));
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let state = strip.read(cx).0.borrow();
        let shown = state.summary_drawn().unwrap();
        let kept = shown.strip_suffix('\u{2026}').unwrap();
        assert!(!kept.is_empty() && summary.starts_with(kept));
        let (_, room, _, _) = state.cut_for.as_ref().unwrap();
        assert!(state.elided.line.as_ref().unwrap().width() <= *room);
    });
}
