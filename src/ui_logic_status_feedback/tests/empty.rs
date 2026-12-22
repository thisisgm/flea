use super::english;
use crate::ui_logic_status_feedback::empty::{Rotation, PHRASES, ROTATE_MS, WELCOME_MS};

const LAST: usize = PHRASES.len() - 1;

fn rest(hero: &mut Rotation, now: u64, index: usize) {
    hero.advance(now);
    let frame = hero.frame(now);
    assert_eq!(
        (
            frame.phrase,
            frame.caption,
            hero.mark_settled(),
            !hero.animating()
        ),
        (index, 1., true, true)
    );
}

fn at(hero: &mut Rotation, now: u64) -> usize {
    hero.advance(now);
    hero.index()
}

/// One appearance plays every caption once, no beat early, then rests on the last with nothing left to wake it.
#[test]
fn captions_play_once_and_rest_on_the_last_phrase() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    for beat in 1..=LAST {
        let now = beat as u64 * ROTATE_MS;
        assert_eq!(hero.next_deadline(), Some(now));
        assert_eq!(at(&mut hero, now - 1), beat - 1);
        assert_eq!(hero.beats(), beat - 1, "no beat before {now} ms");
        assert_eq!(at(&mut hero, now), beat);
        assert_eq!(hero.beats(), beat);
        assert!(hero.animating());
        rest(&mut hero, now + 2400, beat);
    }
    assert_eq!(hero.next_deadline(), None);
    rest(&mut hero, 1000 * ROTATE_MS, LAST);
    assert_eq!((hero.beats(), hero.next_deadline()), (LAST, None));
    hero.show(1000 * ROTATE_MS, true);
    assert_eq!(
        (hero.index(), hero.next_deadline()),
        (0, Some(1001 * ROTATE_MS)),
        "a new appearance plays again"
    );
}

/// Omi moves for one welcome whether or not the captions rotate, and never while hidden or under reduced motion.
#[test]
fn the_welcome_ends_after_the_last_mark_is_drawn() {
    for held in [false, true] {
        let mut hero = Rotation::default();
        assert!(!hero.welcoming(0));
        hero.set_held(held, 0);
        hero.show(100, true);
        assert!(hero.welcoming(100) && hero.welcoming(100 + WELCOME_MS - 1));
        hero.advance(100 + WELCOME_MS);
        assert!(hero.mark_settled() && !hero.welcoming(100 + WELCOME_MS));
        assert_eq!(hero.next_deadline(), None);
        hero.show(90_000, false);
        assert!(hero.welcoming(90_000));
        hero.set_reduced(true, 90_000);
        assert!(!hero.welcoming(90_000));
        hero.set_reduced(false, 90_000);
        assert!(hero.welcoming(90_000));
        hero.hide();
        assert!(!hero.welcoming(90_000));
    }
}

/// A window without the focus holds the welcome in place, and the focus back plays only what was left.
#[test]
fn an_unfocused_window_pauses_the_welcome_and_resumes_it() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    hero.advance(ROTATE_MS + 1000);
    let held = hero.frame(ROTATE_MS + 1000);
    hero.set_paused(true, ROTATE_MS + 1000);
    let back = 50 * ROTATE_MS;
    hero.advance(back);
    assert_eq!((hero.beats(), hero.next_deadline()), (1, None));
    assert_eq!(hero.frame(back), held);
    assert!(!hero.welcoming(back));
    hero.set_paused(false, back);
    assert_eq!(hero.frame(back), held);
    assert_eq!(hero.next_deadline(), Some(back + ROTATE_MS - 1000));
    let left = WELCOME_MS - ROTATE_MS - 1000;
    assert!(hero.welcoming(back + left - 1) && !hero.welcoming(back + left));
    hero.advance(back + left);
    hero.set_paused(true, back + left);
    hero.set_paused(false, 2 * back);
    assert!(
        !hero.welcoming(2 * back),
        "a finished welcome stays finished"
    );
    assert_eq!((hero.index(), hero.next_deadline()), (LAST, None));
    hero.set_paused(true, 2 * back);
    hero.show(3 * back, true);
    hero.set_paused(false, 4 * back);
    assert_eq!(
        hero.next_deadline(),
        Some(4 * back + ROTATE_MS),
        "an appearance behind another window waits whole for the focus"
    );
}

#[test]
fn each_appearance_starts_at_the_first_phrase_after_hide() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    hero.advance(5 * ROTATE_MS + 10);
    hero.hide();
    assert_eq!(hero.next_deadline(), None);
    assert!(!hero.animating());
    hero.advance(30 * ROTATE_MS);
    for entrance in [false, true] {
        let now = 30 * ROTATE_MS;
        hero.show(now, entrance);
        assert_eq!((hero.index(), hero.beats()), (0, 0));
        assert_eq!(hero.next_deadline(), Some(now + ROTATE_MS));
        assert_eq!(at(&mut hero, now + ROTATE_MS - 1), 0);
        assert_eq!(at(&mut hero, now + ROTATE_MS), 1);
        hero.hide();
    }
}

#[test]
fn entrance_and_caption_settle_on_frame_one_in_both_motion_modes() {
    for reduced in [false, true] {
        let mut hero = Rotation::default();
        hero.set_reduced(reduced, 0);
        hero.show(0, true);
        let first = hero.frame(0);
        assert_eq!(
            (first.phrase, first.opacity, first.offset, first.caption),
            (0, 1., 0., 1.)
        );
        hero.advance(ROTATE_MS);
        let next = hero.frame(ROTATE_MS);
        assert_eq!(
            (next.phrase, next.opacity, next.offset, next.caption),
            (usize::from(!reduced), 1., 0., 1.)
        );
        assert_eq!(next.mark_drawn, f32::from(u8::from(reduced)));
    }
}

#[test]
fn reduced_motion_rests_at_once_and_wakes_no_timer() {
    let mut hero = Rotation::default();
    hero.set_reduced(true, 0);
    hero.show(0, true);
    assert!(hero.at_rest() && !hero.animating());
    assert_eq!(hero.next_deadline(), None);
    assert_eq!(at(&mut hero, 20 * ROTATE_MS), 0);
    let frame = hero.frame(0);
    assert_eq!(
        (frame.opacity, frame.caption, frame.mark_drawn),
        (1., 1., 1.)
    );
    let mut mid = Rotation::default();
    mid.show(0, true);
    mid.advance(ROTATE_MS + 10);
    mid.set_reduced(true, ROTATE_MS + 10);
    assert_eq!((mid.index(), mid.frame(ROTATE_MS + 10).caption), (1, 1.));
}

/// ColumnsArea.qml lands a data-held empty folder with animateEntrance off and markItem.settle(): mark and caption whole at once.
#[test]
fn a_held_landing_draws_the_mark_whole_and_still_counts_its_beats() {
    let mut held = Rotation::default();
    held.show(0, false);
    for at in [0, 200, 1000] {
        held.advance(at);
        let frame = held.frame(at);
        assert_eq!(
            (frame.opacity, frame.mark_opacity, frame.mark_drawn),
            (1., 1., 1.),
            "at {at} ms"
        );
    }
    assert!(held.mark_settled() && !held.animating());
    assert_eq!(held.next_deadline(), Some(ROTATE_MS));
    held.advance(ROTATE_MS);
    assert!(
        !held.mark_settled(),
        "a beat replays the mark as the oracle's timer does"
    );
}

/// The oracle's Timer restarts one 2800 ms interval when reduced motion turns off.
#[test]
fn motion_back_on_waits_one_interval_for_the_next_beat() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    hero.advance(ROTATE_MS + 1000);
    hero.set_reduced(true, 4000);
    hero.set_reduced(false, 5000);
    assert_eq!(
        (hero.beats(), hero.next_deadline()),
        (1, Some(5000 + ROTATE_MS))
    );
    hero.advance(5000 + ROTATE_MS);
    assert_eq!(hero.beats(), 2);
}

#[test]
fn between_beats_a_timer_waits_and_hidden_heroes_have_no_deadline() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    hero.advance(5000);
    assert!(!hero.animating());
    assert_eq!(hero.next_deadline(), Some(2 * ROTATE_MS));
    hero.hide();
    assert_eq!(hero.next_deadline(), None);
}

/// EY-249: the beats are the catalog's four pane.empty keys, and the last one stays.
#[test]
fn fixchrome_ey249_the_beats_are_the_catalog_keys_and_stop_on_the_last() {
    let catalog = english();
    let words: Vec<_> = PHRASES.iter().map(|key| catalog.tr(key)).collect();
    assert_eq!(
        words,
        [
            "NOTHING HERE YET",
            "A VERY TIDY FOLDER",
            "NOT A FILE IN SIGHT",
            "QUIET IN HERE",
        ]
    );
    let mut hero = Rotation::default();
    hero.show(0, true);
    let shown: Vec<_> = (1..=2 * PHRASES.len() as u64)
        .map(|beat| {
            let now = beat * ROTATE_MS;
            hero.advance(now);
            hero.index()
        })
        .collect();
    assert_eq!(shown, [1, 2, 3, 3, 3, 3, 3, 3]);
    assert_eq!(hero.next_deadline(), None);
}

/// Held: the first phrase, no beat at any motion setting, the timer stops; released: a full interval later.
#[test]
fn a_held_rotation_never_beats_and_resumes_from_the_first_phrase() {
    let mut hero = Rotation::default();
    hero.show(0, true);
    hero.advance(2 * ROTATE_MS + 10);
    hero.set_held(true, 2 * ROTATE_MS + 10);
    assert_eq!((hero.index(), hero.next_deadline()), (0, None));
    for reduced in [false, true, false] {
        hero.set_reduced(reduced, 3 * ROTATE_MS);
        rest(&mut hero, 40 * ROTATE_MS, 0);
        assert_eq!((hero.beats(), hero.next_deadline()), (0, None));
    }
    hero.hide();
    hero.show(50 * ROTATE_MS, true);
    assert_eq!(hero.next_deadline(), None, "a new appearance stays held");
    hero.set_held(false, 60 * ROTATE_MS);
    assert_eq!(hero.next_deadline(), Some(61 * ROTATE_MS));
    assert_eq!(at(&mut hero, 61 * ROTATE_MS), 1);
}
