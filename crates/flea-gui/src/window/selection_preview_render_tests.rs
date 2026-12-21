use super::*;
use crate::{
    backend::Backend,
    input::cursor_settle::SETTLE_MS,
    state::{tests::shell_with, Shell},
    window::{columns_tests::host, startup::View},
};
use gpui::{TestAppContext, VisualTestContext};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn thumbnail() -> Arc<RenderImage> {
    Arc::new(RenderImage::from_bgra(2, 2, vec![255; 16]).unwrap())
}

fn pending(shell: &Shell, generation: u64) -> Frame {
    Frame {
        subject: Subject::for_pane(
            shell.panes[0].as_ref().unwrap(),
            crate::window::startup::View::Columns,
        )
        .unwrap(),
        generation,
        kind: Kind::Image,
        mounted: Mounted::Basic,
        meta: Some(Json::Null),
        facts: Some(Meta {
            w: 41,
            h: 27,
            ..Default::default()
        }),
        thumb_answered: false,
        thumb_observation: None,
        source: None,
        image: None,
        animation: None,
        animation_source: None,
        quality: Default::default(),
        trace: None,
        failed: false,
        manual: false,
        remote: false,
        _watch: None,
    }
}

fn answer_thumbnail(frame: &mut Frame) {
    frame.image = Some(thumbnail());
    frame.thumb_answered = true;
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PreviewState {
    Active,
    Settling,
    Covered,
}

#[gpui::test]
fn column_render_refines_a_picture_on_the_same_render_that_polls_it(cx: &mut TestAppContext) {
    render_in(cx, PreviewState::Active);
}

#[gpui::test]
fn column_render_defers_early_and_landed_pictures_while_settling(cx: &mut TestAppContext) {
    render_in(cx, PreviewState::Settling);
}

#[gpui::test]
fn column_render_defers_early_and_landed_pictures_while_covered(cx: &mut TestAppContext) {
    render_in(cx, PreviewState::Covered);
}

fn render_in(cx: &mut TestAppContext, state: PreviewState) {
    use super::super::owner::RefinementMode;

    let (backend, requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|_, cx| {
        cx.on_release(move |_, _| drop(requests)).detach();
        let mut shell = shell_with(backend, cx);
        shell.view = View::Columns;
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.cursor = 0;
        Rc::get_mut(&mut host.pane.held).unwrap().rows[0] = RowFacts {
            name: "fixture.jpg".into(),
            icon: "image-x-generic".into(),
            mode: 0o100644,
            ..Default::default()
        };
        shell
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            host::settle(shell, window, cx);
            assert!(shell.shown_view() == View::Columns);
            match state {
                PreviewState::Covered => {
                    assert!(shell.open_quick_look(0, window, cx));
                    assert!(shell.quick_look_open(cx));
                }
                PreviewState::Settling => {
                    let host = shell.panes[0].as_mut().unwrap();
                    host.input.cursor_settle.step(&host.pane);
                    host.input.cursor_settle.step(&host.pane);
                    host.input.cursor_settle.step(&host.pane);
                    assert!(host.input.cursor_settle.waiting(&host.pane));
                }
                PreviewState::Active => (),
            }
        });
    });
    draw(cx);
    let preview = shell.update(cx, |shell, cx| {
        if state == PreviewState::Settling {
            // Keep preview notifications out of the Shell timer observation.
            shell.panes[0].as_mut().unwrap().preview_watch = None;
        }
        let preview = shell.selection_preview(0).unwrap();
        preview.update(cx, |view, _| {
            let expected = match state {
                PreviewState::Active => RefinementMode::Active,
                PreviewState::Settling => RefinementMode::Deferred,
                PreviewState::Covered => RefinementMode::Covered,
            };
            assert!(view.refinement_mode == expected);
            *view.rect.borrow_mut() = None;
            view.drawn = None;
            view.port.0.borrow_mut().loading_at = None;
            view.pending = Some(pending(shell, 42));
        });
        preview
    });

    if state != PreviewState::Active {
        draw(cx);
        preview.read_with(cx, |view, _| {
            let frame = view.pending.as_ref().unwrap();
            assert_eq!(frame.generation, 42);
            assert!(frame.image.is_none());
            assert!(
                frame.quality.requested.is_none(),
                "early_picture stays deferred"
            );
        });
    }
    preview.update(cx, |view, cx| {
        answer_thumbnail(view.pending.as_mut().unwrap());
        cx.notify();
    });
    draw(cx);
    preview.read_with(cx, |view, _| {
        assert!(view.rect.borrow().is_some(), "Shell lays out the preview");
        if state == PreviewState::Covered {
            assert!(view.drawn.is_none(), "the covered preview does not poll");
            assert!(view.pending.as_ref().unwrap().quality.requested.is_none());
        } else {
            assert!(view.pending.is_none(), "poll lands the answered thumbnail");
            let frame = view.drawn.as_ref().unwrap();
            assert_eq!(frame.generation, 42);
            assert_eq!(
                frame.quality.requested.is_some(),
                state == PreviewState::Active
            );
        }
    });

    if state == PreviewState::Covered {
        shell.update(cx, |shell, cx| {
            let host = shell.quick_look.as_ref().unwrap();
            host.view.update(cx, |view, cx| view.close(cx));
            assert!(!shell.quick_look_open(cx));
        });
    }

    if state == PreviewState::Settling {
        cx.run_until_parked();
        let notified = Rc::new(std::cell::Cell::new(0));
        let seen = notified.clone();
        let _watch = cx.update(|_, cx| {
            shell.update(cx, |shell, _| {
                let host = shell.panes[0].as_mut().unwrap();
                if let Some(columns) = host.columns.as_mut() {
                    // The initial Columns draw can rearm its landing timer while parking.
                    columns.timer = None;
                }
            });
            cx.observe(&shell, move |_, _| seen.set(seen.get() + 1))
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(SETTLE_MS - 1));
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.input.cursor_settle.waiting(&host.pane));
        });
        assert_eq!(notified.get(), 0, "no repaint before settle expires");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1));
        cx.run_until_parked();
        assert!(notified.get() >= 1, "the settle timer requests a repaint");
    }

    if state != PreviewState::Active {
        draw(cx);
        preview.read_with(cx, |view, _| {
            assert!(view.refinement_mode == RefinementMode::Active);
            let frame = view.drawn.as_ref().unwrap();
            assert_eq!(frame.generation, 42);
            assert!(
                frame.quality.requested.is_some(),
                "the first active render refines"
            );
        });
    }
}
