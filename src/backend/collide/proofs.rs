use super::{Collide, Place, Policy, Table, HOLDS_SOURCE};
use std::hash::RandomState;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

#[kani::proof]
#[kani::unwind(10)]
fn only_exact_replace_token_authorizes_replacement() {
    let bytes: [u8; 8] = kani::any();
    let len = kani::any_where(|len: &usize| *len <= bytes.len());
    kani::assume(bytes.is_ascii());
    // SAFETY: Every input byte is ASCII.
    let word = unsafe { std::str::from_utf8_unchecked(&bytes[..len]) };
    assert_eq!(Collide::from_word(word) == Collide::Replace, word == "replace");
}

// Supply independent answers to the filesystem checks without opening paths.
#[expect(dead_code, reason = "Kani uses the function through its stub attribute")]
fn covers(policy: &Policy, _: &Path, _: &Path, _: Option<(&Table, bool)>) -> bool {
    policy.on_fat
}

#[expect(dead_code, reason = "Kani uses the function through its stub attribute")]
fn guard(policy: &Policy, _: &Path, _: &Path) -> Option<&'static str> {
    (policy.inner == Some(Collide::Refuse)).then_some(HOLDS_SOURCE)
}

#[expect(dead_code, reason = "Kani uses the function through its stub attribute")]
fn keep(dst: PathBuf) -> Place {
    Place::Land { to: dst, replace: false }
}

#[expect(dead_code, reason = "Kani uses the function through its stub attribute")]
fn fixed_seed() -> RandomState {
    // SAFETY: The pinned Kani std's RandomState holds two u64s. The empty maps are never queried.
    unsafe { std::mem::transmute([0u64; 2]) }
}

#[kani::proof]
#[kani::unwind(6)]
#[kani::stub(Policy::covers_with, covers)]
#[kani::stub(Policy::guard, guard)]
#[kani::stub(super::keep_both, keep)]
#[kani::stub(RandomState::new, fixed_seed)]
fn replacement_requires_choice_review_and_clear_guard() {
    let choices = [
        None, Some(Collide::Refuse), Some(Collide::Keep), Some(Collide::Replace),
        Some(Collide::Skip), Some(Collide::Merge),
    ];
    let choice = choices[kani::any_where(|i: &usize| *i < choices.len())];
    let (covered, guarded, here, moving) = kani::any();
    let policy = ManuallyDrop::new(Policy {
        choice,
        inner: if guarded { Some(Collide::Refuse) } else { None },
        on_fat: covered,
        ..Policy::default()
    });
    let path = Path::new("/d/a");
    let place = ManuallyDrop::new(
        policy.place_with(Path::new("/s/a"), path.to_path_buf(), here, moving, None),
    );
    let replace = matches!(&*place, Place::Land { replace: true, .. });
    assert_eq!(replace, choice == Some(Collide::Replace) && !here && covered && !guarded);
}
