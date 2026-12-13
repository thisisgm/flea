use super::*;
use gpui::{
    div, prelude::*, AnyView, FocusHandle, Render, TestAppContext, TestDispatcher,
    VisualTestContext,
};

struct Host {
    child: AnyView,
    focus: FocusHandle,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(|event, window, cx| {
                key(event, window, cx);
            })
            .child(self.child.clone())
    }
}

pub(in crate::g2::doc_preview) fn run<V: Render + 'static>(
    build: impl FnOnce(&mut Window, &mut gpui::Context<V>) -> V,
    test: impl FnOnce(gpui::Entity<V>, &mut VisualTestContext),
) {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    let mut view = None;
    let w = cx.open_window(size(px(520.), px(400.)), |window, cx| {
        let child = cx.new(|cx| build(window, cx));
        view = Some(child.clone());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Host {
            child: child.into(),
            focus,
        }
    });
    let mut visual = VisualTestContext::from_window(w.into(), &cx);
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    test(view.expect("mounted view"), &mut visual);
}

pub(in crate::g2::doc_preview) fn endpoints(
    selection: &Selection,
) -> (Point<Pixels>, Point<Pixels>) {
    let first = selection.spans.first().expect("first run");
    let last = selection.spans.last().expect("last run");
    (
        point(first.bounds.left(), first.bounds.center().y),
        point(
            last.bounds.right().min(last.clip.right() - px(0.1)),
            last.bounds.center().y,
        ),
    )
}

pub(in crate::g2::doc_preview) fn drag_points(
    start: Point<Pixels>,
    end: Point<Pixels>,
    cx: &mut VisualTestContext,
) {
    use gpui::{Modifiers, MouseButton};
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
}

pub(in crate::g2::doc_preview) fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}
