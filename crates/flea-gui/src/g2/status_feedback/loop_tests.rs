//! Caption scheduling on GPUI's executor clock, including actual tracked-text paints.
use super::caption::PAINTED;
use super::hero_tests::{focus, frame, open, read, run, FRAME};
use flea::ui_logic_status_feedback::empty::{PHRASES, ROTATE_MS};
use gpui::TestAppContext;

const LAST: usize = PHRASES.len() - 1;

#[gpui::test]
fn captions_play_once_with_one_timer_a_beat_then_leave_no_timer_frame_or_paint(
    cx: &mut TestAppContext,
) {
    let handle = open(cx);
    run(cx, handle, 2400);
    let mut elapsed = 2400;
    let (mut paints, mut idle) = (0, 0);
    // One whole cycle past the last beat, so the settled captions are watched as long as the moving ones.
    for beat in 1..=LAST + PHRASES.len() {
        let timers = read(cx, handle, |hero| hero.counters.timers.get());
        for _ in 0..ROTATE_MS / FRAME {
            let before = read(cx, handle, |hero| {
                (hero.counters.frames.get(), hero.counters.renders.get())
            });
            PAINTED.with(|painted| *painted.borrow_mut() = Some(Vec::new()));
            assert_eq!(frame(cx, handle), 0, "a caption asks for no frame");
            let painted = PAINTED.with(|painted| painted.borrow_mut().take().unwrap());
            let after = read(cx, handle, |hero| {
                (hero.counters.frames.get(), hero.counters.renders.get())
            });
            elapsed += FRAME;
            let painted = usize::from(!painted.is_empty());
            assert_eq!(after.0, before.0);
            paints += painted;
            if beat > LAST || elapsed % ROTATE_MS >= FRAME {
                assert_eq!((painted, after.1 - before.1), (0, 0), "idle at {elapsed}ms");
                idle += 1;
            }
        }
        assert_eq!(
            read(cx, handle, |hero| (
                hero.rotation().beats(),
                hero.rotation().index()
            )),
            (beat.min(LAST), beat.min(LAST))
        );
        // The beat that shows the last caption arms nothing after it.
        assert_eq!(
            read(cx, handle, |hero| hero.counters.timers.get()) - timers,
            usize::from(beat < LAST),
            "timers after beat {beat}"
        );
    }
    assert_eq!(paints, LAST);
    eprintln!("FB1_CAPTION_WELCOME beats={LAST} caption_paints={paints} idle_samples={idle} idle_paints=0");
}

#[gpui::test]
fn an_unfocused_window_holds_its_caption_without_a_timer_and_finishes_on_return(
    cx: &mut TestAppContext,
) {
    let handle = open(cx);
    run(cx, handle, ROTATE_MS + 2 * FRAME);
    let state = |cx: &mut TestAppContext| {
        read(cx, handle, |hero| {
            (hero.rotation().beats(), hero.counters.timers.get())
        })
    };
    assert_eq!(state(cx).0, 1);
    gpui::VisualTestContext::from_window(handle.into(), cx).deactivate_window();
    frame(cx, handle);
    let held = state(cx);
    assert_eq!(run(cx, handle, 3 * PHRASES.len() as u64 * ROTATE_MS), 0);
    assert_eq!(state(cx), held, "no beat and no timer without the focus");
    focus(cx, handle);
    run(cx, handle, ROTATE_MS);
    assert_eq!(state(cx).0, 2, "the welcome goes on from where it stood");
    run(cx, handle, PHRASES.len() as u64 * ROTATE_MS);
    let settled = state(cx);
    assert_eq!(settled.0, LAST);
    gpui::VisualTestContext::from_window(handle.into(), cx).deactivate_window();
    focus(cx, handle);
    assert_eq!(run(cx, handle, 3 * PHRASES.len() as u64 * ROTATE_MS), 0);
    assert_eq!(state(cx), settled, "a finished welcome does not replay");
}

#[gpui::test]
fn enabling_reduced_motion_cancels_the_waiting_beat(cx: &mut TestAppContext) {
    let handle = open(cx);
    run(cx, handle, 2400);
    cx.update(|cx| cx.set_reduce_motion(true));
    frame(cx, handle);
    let before = read(cx, handle, |hero| {
        (hero.counters.renders.get(), hero.counters.timers.get())
    });
    assert_eq!(run(cx, handle, 3 * PHRASES.len() as u64 * ROTATE_MS), 0);
    assert_eq!(
        read(cx, handle, |hero| (
            hero.counters.renders.get(),
            hero.counters.timers.get()
        )),
        before
    );
}

#[gpui::test]
fn a_hidden_window_cancels_caption_work_until_a_fresh_appearance(cx: &mut TestAppContext) {
    let handle = open(cx);
    run(cx, handle, ROTATE_MS + FRAME);
    assert_eq!(read(cx, handle, |hero| hero.rotation().index()), 1);
    let asked = read(cx, handle, |hero| hero.counters.frames.get());
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_visibility_change(gpui::WindowVisibility::Hidden);
    frame(cx, handle);
    assert_eq!(
        read(cx, handle, |hero| hero.counters.frames.get()),
        asked,
        "no animation frame is requested after the hide"
    );
    let counts = |cx: &mut TestAppContext| {
        read(cx, handle, |hero| {
            (
                hero.counters.renders.get(),
                hero.counters.frames.get(),
                hero.counters.timers.get(),
            )
        })
    };
    let hidden = counts(cx);
    assert_eq!(run(cx, handle, 3 * PHRASES.len() as u64 * ROTATE_MS), 0);
    assert_eq!(counts(cx), hidden);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .simulate_visibility_change(gpui::WindowVisibility::Visible);
    frame(cx, handle);
    assert_eq!(
        read(cx, handle, |hero| (
            hero.rotation().index(),
            hero.rotation().beats()
        )),
        (0, 0)
    );
    let resumed = counts(cx);
    assert_eq!(run(cx, handle, ROTATE_MS - 2 * FRAME), 0);
    assert_eq!(counts(cx), resumed);
    run(cx, handle, 3 * FRAME);
    assert_eq!(read(cx, handle, |hero| hero.rotation().beats()), 1);
}
