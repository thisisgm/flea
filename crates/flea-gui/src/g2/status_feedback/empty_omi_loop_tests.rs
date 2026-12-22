//! One welcome moves Omi above a cached pane; a settled or unfocused empty folder schedules nothing.
use super::empty_omi_tests::{dual_scenes, edit, open, sample_players};
use super::hero::EmptyLook;
use super::hero_tests::{focus, frame, run, FRAME};
use crate::state::Shell;
use flea::ui_logic_status_feedback::empty::{PHRASES, ROTATE_MS, WELCOME_MS};
use gpui::TestAppContext;

type Handle = gpui::WindowHandle<crate::window::root::Root>;

/// Renders, timers and Omi frame requests of both heroes, which stand still only when nothing is scheduled.
fn work(cx: &mut TestAppContext, handle: Handle) -> [(usize, usize, usize, usize); 2] {
    edit(cx, handle, |shell, _, cx| {
        [0, 1].map(|side| {
            let hero = shell.surfaces[side].hero.as_ref().unwrap().read(cx);
            (
                hero.counters.renders.get(),
                hero.counters.timers.get(),
                hero.omi.counters.requests.get(),
                hero.omi.counters.writes.get(),
            )
        })
    })
}

fn renders(cx: &mut TestAppContext, handle: Handle) -> [usize; 2] {
    work(cx, handle).map(|(renders, ..)| renders)
}

fn beats(cx: &mut TestAppContext, handle: Handle) -> [usize; 2] {
    edit(cx, handle, |shell, _, cx| {
        [0, 1].map(|side| {
            let hero = shell.surfaces[side].hero.as_ref().unwrap().read(cx);
            hero.rotation().beats()
        })
    })
}

/// Zero frame callbacks, timers, samples and renders over a minute of platform frames.
fn assert_idle(cx: &mut TestAppContext, handle: Handle, why: &str) {
    let before = work(cx, handle);
    let shell = cx.update(|cx| Shell::empty_omi_shell_renders(cx));
    assert_eq!(run(cx, handle, 60_000), 0, "{why}: a frame was requested");
    assert_eq!(work(cx, handle), before, "{why}");
    assert_eq!(
        cx.update(|cx| Shell::empty_omi_shell_renders(cx)),
        shell,
        "{why}: the Shell rendered"
    );
}

#[gpui::test]
fn empty_omi_plays_one_welcome_without_rendering_the_panes_then_schedules_nothing(
    cx: &mut TestAppContext,
) {
    cx.update(Shell::observe_empty_omi_shell_renders);
    let mut players = std::array::from_fn(|_| {
        let mut player = omi::Player::with_options(
            &omi::Kit::bundled(),
            omi::Options {
                mode: Some("thinking".into()),
                ..Default::default()
            },
        );
        player.frame(0.);
        player
    });
    let handle = open(cx, true);
    // The window took the focus after its first frame, so Omi starts from its rest pose here.
    sample_players(cx, handle, &mut players);
    let last = PHRASES.len() - 1;
    for hold in 0..=last {
        while beats(cx, handle) != [hold; 2] {
            assert_eq!(frame(cx, handle), 1);
            sample_players(cx, handle, &mut players);
        }
        let before = renders(cx, handle);
        let pane_renders = cx.update(|cx| Shell::empty_omi_shell_renders(cx));
        assert!(
            pane_renders > 0,
            "opening the real Shell exercises the probe"
        );
        let scene = dual_scenes(cx, handle, &players);
        let mut changed = [false; 2];
        for _ in 0..16 {
            assert_eq!(frame(cx, handle), 1, "both empty Omis share one callback");
            sample_players(cx, handle, &mut players);
            let next = dual_scenes(cx, handle, &players);
            for side in 0..2 {
                changed[side] |= next[side] != scene[side];
            }
        }
        assert!(
            changed.into_iter().all(|side| side),
            "each Omi animates after beat {hold}"
        );
        assert_eq!(
            cx.update(|cx| Shell::empty_omi_shell_renders(cx)),
            pane_renders,
            "Omi ticks must not re-enter the cached Shell/pane renderer"
        );
        assert_eq!(
            renders(cx, handle),
            before,
            "Omi ticks leave both heroes and captions cached"
        );
    }
    run(cx, handle, WELCOME_MS - last as u64 * ROTATE_MS);
    edit(cx, handle, |shell, _, cx| {
        for surface in &shell.surfaces {
            let hero = surface.hero.as_ref().unwrap().read(cx);
            assert!(hero.omi.shown(), "Omi stays on the pane");
            assert_eq!(hero.omi.offset(), 0., "Omi holds its rest pose");
            assert_eq!(hero.rotation().next_deadline(), None);
        }
    });
    assert_idle(cx, handle, "settled");

    // A genuine Shell invalidation must be visible to this independent render observer.
    let pane_renders = cx.update(|cx| Shell::empty_omi_shell_renders(cx));
    edit(cx, handle, |_, _, cx| cx.notify());
    frame(cx, handle);
    assert!(
        cx.update(|cx| Shell::empty_omi_shell_renders(cx)) > pane_renders,
        "Shell invalidation must increment the actual render probe"
    );
    assert_idle(cx, handle, "a repaint does not start Omi again");
    edit(cx, handle, |shell, _, cx| {
        for surface in &shell.surfaces {
            let hero = surface.hero.clone().unwrap();
            hero.update(cx, |hero, cx| hero.show(true, cx));
        }
    });
    frame(cx, handle);
    assert!(
        run(cx, handle, 64) > 0,
        "a fresh appearance plays the welcome"
    );
    assert_eq!(beats(cx, handle), [0; 2]);
}

#[gpui::test]
fn omi_without_rotating_captions_settles_too(cx: &mut TestAppContext) {
    cx.update(Shell::observe_empty_omi_shell_renders);
    cx.update(|cx| {
        cx.set_global(EmptyLook {
            omi: true,
            rotate: false,
        })
    });
    let handle = open(cx, true);
    assert_eq!(run(cx, handle, 1024), 1024 / FRAME as usize);
    run(cx, handle, WELCOME_MS);
    assert_eq!(beats(cx, handle), [0; 2]);
    assert_idle(cx, handle, "held captions");
}

#[gpui::test]
fn an_unfocused_window_rests_omi_and_the_focus_back_finishes_the_welcome(cx: &mut TestAppContext) {
    cx.update(Shell::observe_empty_omi_shell_renders);
    let handle = open(cx, true);
    run(cx, handle, ROTATE_MS + 1024);
    assert_eq!(beats(cx, handle), [1; 2]);
    gpui::VisualTestContext::from_window(handle.into(), cx).deactivate_window();
    frame(cx, handle);
    frame(cx, handle);
    assert_idle(cx, handle, "unfocused");
    assert_eq!(beats(cx, handle), [1; 2]);
    focus(cx, handle);
    frame(cx, handle);
    assert!(run(cx, handle, 64) > 0, "the focus back moves Omi again");
    run(cx, handle, WELCOME_MS);
    assert_eq!(beats(cx, handle), [PHRASES.len() - 1; 2]);
    assert_idle(cx, handle, "settled after the return");
}

#[gpui::test]
fn the_shipped_still_folder_schedules_nothing_from_its_first_frame(cx: &mut TestAppContext) {
    cx.update(Shell::observe_empty_omi_shell_renders);
    cx.update(|cx| cx.set_global(EmptyLook::default()));
    let handle = open(cx, true);
    let parts = ["fb1-hero-mark", "fb1-hero-caption"];
    super::hero_tests::bounds(cx, handle, &parts);
    assert_idle(cx, handle, "fresh profile");
    let set = |cx: &mut TestAppContext, look| {
        cx.update(|cx| cx.set_global(look));
        frame(cx, handle);
    };
    set(cx, EmptyLook::with_omi());
    assert!(run(cx, handle, 1024) > 0, "the opt-ins still play");
    set(cx, EmptyLook::default());
    // The one frame Omi had already asked for is delivered; nothing asks for another.
    frame(cx, handle);
    assert_idle(cx, handle, "both rows off again in the middle of a welcome");
    gpui::VisualTestContext::from_window(handle.into(), cx).deactivate_window();
    frame(cx, handle);
    focus(cx, handle);
    frame(cx, handle);
    assert_idle(cx, handle, "after the focus left and came back");
    for (_, timers, requests, writes) in work(cx, handle) {
        assert!(
            timers <= 1 && requests > 0 && writes > 0,
            "only the opt-in worked"
        );
    }
}
