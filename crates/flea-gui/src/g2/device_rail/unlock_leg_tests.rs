//! A hung or cancelled udisks leg ends by its own bound, and nothing it mounted keeps the container open.
use super::process::Outcome;
use super::unlock::{Card, Effect, Phase, Proc, Stage};
use flea::ui_logic_device_rail::unlock::{lock_note, mount_note};

/// Generous for a test clock: every leg's bound is well under it.
const LONG: u64 = 1_000_000;

fn answer(code: i32, stdout: &str) -> Outcome {
    Outcome {
        code,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

fn mounting() -> Card {
    let mut card = Card::new();
    card.open_for("/dev/sdb1", "Backup", 0, "crypto_LUKS", "2");
    card.type_text("fixture passphrase");
    card.submit(0);
    card.started(Proc::Unlock);
    let effects = card.exited(
        Proc::Unlock,
        &answer(0, "Unlocked /dev/sdb1 as /dev/dm-4.\n"),
        1,
    );
    assert_eq!(
        run(&effects),
        "Mount udisksctl mount --block-device /dev/dm-4"
    );
    card
}

/// The one child these effects start, as its slot and command line.
fn run(effects: &[Effect]) -> String {
    match effects {
        [Effect::Start(proc, job)] => format!("{proc:?} {}", job.argv.join(" ")),
        other => panic!("one child starts: {other:?}"),
    }
}

fn expire(card: &mut Card, proc: Proc) -> u64 {
    let due = card.deadline().expect("a running leg is bounded");
    assert!(card.tick(due - 1).is_empty(), "nothing ends early");
    let effects = card.tick(due);
    assert!(
        matches!(&effects[..], [Effect::Kill(killed)] if *killed == proc),
        "{effects:?}"
    );
    assert_eq!(card.deadline(), None, "one bound expires once");
    due
}

const UNMOUNT: &str = "Mount udisksctl unmount --block-device /dev/dm-4";
const LOCK: &str = "Lock udisksctl lock --block-device /dev/sdb1";

#[test]
fn l8_a_hung_mount_is_ended_unmounted_and_relocked() {
    let mut card = mounting();
    let now = expire(&mut card, Proc::Mount);
    assert_eq!(
        run(&card.exited(Proc::Mount, &answer(-1, ""), now)),
        UNMOUNT
    );
    assert_eq!(
        run(&card.exited(Proc::Mount, &answer(1, ""), now + 1)),
        LOCK
    );
    card.exited(Proc::Lock, &answer(0, ""), now + 2);
    assert!(card.opened && card.phase == Phase::Typing);
    assert_eq!(card.note, Some((mount_note("Backup"), true)));
    assert_eq!((card.stage(), card.deadline()), (Stage::Idle, None));
}

#[test]
fn l8_a_hung_read_only_retry_is_bounded_too() {
    let mut card = mounting();
    card.exited(Proc::Mount, &answer(1, ""), 2);
    let retry = card.exited(Proc::Mount, &answer(0, "ntfs\n"), 3);
    assert!(run(&retry).ends_with("--options ro"));
    let now = expire(&mut card, Proc::Mount);
    assert_eq!(
        run(&card.exited(Proc::Mount, &answer(-1, ""), now)),
        UNMOUNT
    );
}

#[test]
fn l8_every_leg_of_a_dead_udisks_ends_and_the_card_can_try_again() {
    let mut card = mounting();
    let now = expire(&mut card, Proc::Mount);
    card.exited(Proc::Mount, &answer(-1, ""), now);
    let now = expire(&mut card, Proc::Mount);
    assert_eq!(run(&card.exited(Proc::Mount, &answer(-1, ""), now)), LOCK);
    let now = expire(&mut card, Proc::Lock);
    let effects = card.exited(Proc::Lock, &answer(-1, ""), now);
    assert!(
        matches!(&effects[..], [Effect::LockFailed(note)] if *note == lock_note("Backup")),
        "{effects:?}"
    );
    card.type_text("again");
    assert!(run(&card.submit(now + 1)).starts_with("Unlock "));
}

#[test]
fn l8_a_cancelled_mount_that_landed_is_unmounted_before_its_container_is_locked() {
    let mut card = mounting();
    assert!(matches!(
        &card.close()[..],
        [Effect::Kill(Proc::Mount), Effect::Closed]
    ));
    let landed = answer(0, "Mounted /dev/dm-4 at /run/media/gm/Backup\n");
    assert_eq!(run(&card.exited(Proc::Mount, &landed, 5)), UNMOUNT);
    assert_eq!(run(&card.exited(Proc::Mount, &answer(0, ""), 6)), LOCK);
    assert!(card.exited(Proc::Lock, &answer(0, ""), 7).is_empty());
    assert!(!card.opened && card.stage() == Stage::Idle);
    assert!(card.tick(LONG).is_empty(), "nothing is left armed");
}

#[test]
fn l8_a_refused_mount_left_nothing_to_unmount() {
    let mut card = mounting();
    card.close();
    assert_eq!(run(&card.exited(Proc::Mount, &answer(1, ""), 5)), LOCK);
}

#[test]
fn l8_cancel_during_the_way_back_out_lets_the_unmount_finish() {
    let mut card = mounting();
    let now = expire(&mut card, Proc::Mount);
    card.exited(Proc::Mount, &answer(-1, ""), now);
    assert!(
        matches!(&card.close()[..], [Effect::Closed]),
        "killing the unmount would leave the container open"
    );
    assert_eq!(
        run(&card.exited(Proc::Mount, &answer(0, ""), now + 1)),
        LOCK
    );
}
