use super::Identity;

pub(super) fn identity() -> Identity {
    Identity {
        dev: kani::any(),
        ino: kani::any(),
        size: kani::any(),
        mtime: kani::any(),
        nanos: kani::any(),
        mode: kani::any(),
    }
}

#[kani::proof]
fn trash_survivor_is_the_reviewed_item() {
    let (was, now) = (identity(), identity());
    let same_node = (was.dev, was.ino, was.mode) == (now.dev, now.ino, now.mode);
    let same_contents = (was.size, was.mtime, was.nanos) == (now.size, now.mtime, now.nanos);
    let directory = was.mode & 0o170000 == 0o040000;
    assert_eq!(was.matches_survivor(&now), same_node && (directory || same_contents));
}
