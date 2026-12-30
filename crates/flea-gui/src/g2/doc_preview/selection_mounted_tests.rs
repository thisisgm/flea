use super::*;
use gpui::{div, prelude::*, AnyView, FocusHandle, Render, TestAppContext, VisualTestContext};
use std::rc::Rc;

struct Host {
    child: AnyView,
    focus: FocusHandle,
    inset: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(|event, window, cx| {
                key(event, window, cx);
            })
            .child(
                div()
                    .size_full()
                    .when(self.inset, |frame| frame.p_8())
                    .child(self.child.clone()),
            )
    }
}

pub(in crate::g2::doc_preview) fn run<V: Render + 'static>(
    build: impl FnOnce(&mut Window, &mut gpui::Context<V>) -> V,
    test: impl FnOnce(gpui::Entity<V>, &mut VisualTestContext),
) {
    mount(false, build, test);
}

pub(in crate::g2::doc_preview) fn run_inset<V: Render + 'static>(
    build: impl FnOnce(&mut Window, &mut gpui::Context<V>) -> V,
    test: impl FnOnce(gpui::Entity<V>, &mut VisualTestContext),
) {
    mount(true, build, test);
}

fn mount<V: Render + 'static>(
    inset: bool,
    build: impl FnOnce(&mut Window, &mut gpui::Context<V>) -> V,
    test: impl FnOnce(gpui::Entity<V>, &mut VisualTestContext),
) {
    let mut cx = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let mut view = None;
    let w = cx.open_window(size(px(520.), px(400.)), |window, cx| {
        let child = cx.new(|cx| build(window, cx));
        view = Some(child.clone());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Host {
            child: child.into(),
            focus,
            inset,
        }
    });
    let mut visual = VisualTestContext::from_window(w.into(), &cx);
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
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
    cx.update(|_, cx| {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
    })
}

pub(in crate::g2::doc_preview) fn file(bytes: &[u8]) -> (std::fs::File, String) {
    use std::{io::Write, os::fd::FromRawFd};
    unsafe extern "C" {
        fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const MFD_CLOEXEC: u32 = 1;
    // SAFETY: The name is NUL-terminated and these flags request close on exec.
    let fd = unsafe { memfd_create(c"flea-preview-selection".as_ptr(), MFD_CLOEXEC) };
    assert!(fd >= 0);
    // SAFETY: A successful memfd_create returns a new owned descriptor.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(bytes).expect("write selection fixture");
    (file, format!("/proc/self/fd/{fd}"))
}

pub(in crate::g2::doc_preview) fn assert_idle_click_silent<V: 'static>(
    view: &gpui::Entity<V>,
    cx: &mut VisualTestContext,
) {
    let calls = Rc::new(std::cell::Cell::new(0));
    let observed = Rc::clone(&calls);
    let _sub = cx.update(|_, cx| cx.observe(view, move |_, _| observed.set(observed.get() + 1)));
    cx.simulate_click(point(px(2.), px(2.)), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(calls.get(), 0);
}

pub(in crate::g2::doc_preview) fn click_count(
    at: Point<Pixels>,
    count: usize,
    cx: &mut VisualTestContext,
) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: count,
    });
}
