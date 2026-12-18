//! A listing that lands inside `delay::SHOW_AFTER_MS` never draws its loading mark; one still out draws it at the delay.
use crate::{
    backend::Backend,
    feedback::delay::SHOW_AFTER_MS,
    pane::swap::{Options, CAP_MS},
    state::{tests::shell_with, Shell},
    window::root::Root,
};
use gpui::{AppContext, TestAppContext, WindowHandle};
use std::time::Duration;

// The request receiver is returned so the backend keeps accepting requests for the test's length.
fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, impl Sized + use<>) {
    let (backend, requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| Root {
        shell: cx.new(|cx| shell_with(backend, cx)),
    });
    (handle, requests)
}

fn shell<R>(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    update: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>) -> R,
) -> R {
    handle
        .update(cx, |root, window, cx| {
            root.shell
                .clone()
                .update(cx, |shell, cx| update(shell, window, cx))
        })
        .unwrap()
}

// Asks for /slow and answers the pane clock's time of the ask and the listing number its rows will carry.
fn navigate(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> (u64, usize) {
    shell(cx, handle, |shell, window, cx| {
        let listing = shell.panes[0].as_ref().unwrap().pane.held.listing + 1;
        assert!(shell.navigate(0, "/slow".into(), None, Options::default(), window, cx));
        (shell.panes[0].as_ref().unwrap().pane.swap.since, listing)
    })
}

// Runs the pane's own timer step at `at`, as its transition deadline does, and answers whether the pane changed.
fn tick(cx: &mut TestAppContext, handle: WindowHandle<Root>, at: u64) -> bool {
    shell(cx, handle, |shell, _, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        let changed = host.pane.tick(at);
        if changed {
            host.changed(&shell.locale);
            cx.notify();
        }
        changed
    })
}

fn frames(cx: &mut TestAppContext, handle: WindowHandle<Root>, count: usize) {
    for _ in 0..count {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

fn land(cx: &mut TestAppContext, handle: WindowHandle<Root>, listing: usize) {
    shell(cx, handle, |shell, window, cx| {
        for line in [
            r#"{"t":"listed","path":"/slow","n":1}"#.to_owned(),
            format!(
                r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{{"n":"a","d":false,"s":0,"m":0,"p":33188,"i":"text"}}]}}"#
            ),
        ] {
            shell.receive(0, Backend::test_reply_line(&line), window, cx);
        }
    });
}

// The mark was never shown, painted or asked for a frame, and the pane does not count it drawn.
fn assert_no_mark(cx: &mut TestAppContext, handle: WindowHandle<Root>, when: &str) {
    shell(cx, handle, |shell, _, _| {
        assert!(
            !shell.mark_drawn(0),
            "{when}: the pane drew its loading state"
        );
        let mark = &shell.panes[0].as_ref().unwrap().pane.swap.mark;
        assert!(!mark.shown(), "{when}: the mark was shown");
        assert_eq!(mark.counters.frames.get(), 0, "{when}: mark frames");
        assert_eq!(
            mark.counters.requests.get(),
            0,
            "{when}: mark frame requests"
        );
    });
}

#[gpui::test]
fn a_listing_that_lands_inside_the_delay_never_draws_its_mark(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let (since, listing) = navigate(cx, handle);
    assert!(tick(cx, handle, since + CAP_MS), "the cap falls back");
    frames(cx, handle, 10);
    assert_no_mark(cx, handle, "after the cap");
    shell(cx, handle, |shell, _, _| {
        let swap = &shell.panes[0].as_ref().unwrap().pane.swap;
        assert!(swap.fell_back && !swap.revealed);
        // The one wake still owed is the reveal at the delay, never a frame loop.
        let at = since + CAP_MS;
        assert_eq!(
            swap.deadline(at),
            Some(Duration::from_millis(SHOW_AFTER_MS - CAP_MS))
        );
    });
    assert!(
        !tick(cx, handle, since + SHOW_AFTER_MS - 1),
        "nothing is due before the delay"
    );
    land(cx, handle, listing);
    frames(cx, handle, 10);
    assert_no_mark(cx, handle, "after landing");
    shell(cx, handle, |shell, _, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.state.kind, crate::pane::states::Kind::Ready);
        assert!(!pane.busy());
        assert_eq!(pane.swap.counters.shown_ms, 0);
        assert_eq!(pane.swap.deadline(pane.now()), None, "no wake is left");
    });
}

#[gpui::test]
fn a_wait_whose_mark_is_drawn_keeps_it_across_a_superseding_place(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let (since, _) = navigate(cx, handle);
    assert!(tick(cx, handle, since + CAP_MS));
    assert!(tick(cx, handle, since + SHOW_AFTER_MS));
    let next = shell(cx, handle, |shell, window, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.loading_caption(&[]).ends_with(" · slow"));
        let options = Options {
            supersede: true,
            ..Options::default()
        };
        assert!(shell.navigate(0, "/slower".into(), None, options, window, cx));
        shell.panes[0].as_ref().unwrap().pane.swap.since
    });
    assert!(tick(cx, handle, next + CAP_MS), "the new cap falls back");
    frames(cx, handle, 2);
    shell(cx, handle, |shell, _, _| {
        assert!(
            shell.mark_drawn(0),
            "a wait already past the delay does not start it again"
        );
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.loading_caption(&[]).ends_with(" · slower"));
    });
}

#[gpui::test]
fn a_listing_still_out_at_the_delay_draws_its_mark_then_and_never_before(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    let (since, listing) = navigate(cx, handle);
    assert!(tick(cx, handle, since + CAP_MS));
    frames(cx, handle, 4);
    assert!(!tick(cx, handle, since + SHOW_AFTER_MS - 1));
    frames(cx, handle, 4);
    assert_no_mark(cx, handle, "one millisecond before the delay");
    assert!(
        tick(cx, handle, since + SHOW_AFTER_MS),
        "the delay reveals the mark"
    );
    assert!(
        !tick(cx, handle, since + SHOW_AFTER_MS + 1),
        "the reveal changes the pane once"
    );
    frames(cx, handle, 10);
    shell(cx, handle, |shell, _, _| {
        assert!(shell.mark_drawn(0));
        let mark = &shell.panes[0].as_ref().unwrap().pane.swap.mark;
        assert!(mark.shown());
        assert!(
            mark.counters.frames.get() >= 8,
            "the mark crawls once drawn"
        );
    });
    land(cx, handle, listing);
    // Past the drawn minimum the rows replace the mark as they did before the delay existed.
    tick(cx, handle, since + SHOW_AFTER_MS + 10_000);
    frames(cx, handle, 2);
    shell(cx, handle, |shell, _, _| {
        assert!(!shell.panes[0].as_ref().unwrap().pane.busy());
        assert!(!shell.mark_drawn(0));
    });
}

thread_local! {
    static LOADING_INK: std::cell::Cell<Option<gpui::Hsla>> = const { std::cell::Cell::new(None) };
}

pub(super) fn record_loading_ink(ink: gpui::Hsla) {
    LOADING_INK.set(Some(ink));
}

#[gpui::test]
fn glass_p1_loading_hero_uses_the_listing_muted_ink(cx: &mut TestAppContext) {
    use crate::{palette::Theme, window::glass};
    use gpui::WindowBackgroundAppearance as Appearance;

    let (handle, _requests) = open(cx);
    let colors =
        "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\naccent='#81a1c1'";
    let theme = Theme {
        glass: glass::Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let muted = theme.glass.chrome_inks.expect("glass inks")[2];
    assert_ne!(theme.muted, muted);
    let (since, _) = navigate(cx, handle);
    assert!(tick(cx, handle, since + CAP_MS));
    assert!(tick(cx, handle, since + SHOW_AFTER_MS));
    for (appearance, expected) in [
        (Appearance::Transparent, muted),
        (Appearance::Opaque, theme.muted),
    ] {
        shell(cx, handle, |shell, window, cx| {
            assert!(shell.mark_drawn(0));
            cx.set_global(theme);
            glass::mount(window, appearance, cx);
            cx.notify();
        });
        LOADING_INK.set(None);
        frames(cx, handle, 1);
        assert_eq!(LOADING_INK.get(), Some(expected), "{appearance:?}");
    }
}
