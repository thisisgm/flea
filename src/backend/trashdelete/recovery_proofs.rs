use super::same_node;
use super::super::proofs::identity;

#[kani::proof]
fn trash_recovery_requires_the_same_node() {
    let (a, b) = (identity(), identity());
    let same = (a.dev, a.ino, a.mode & 0o170000) == (b.dev, b.ino, b.mode & 0o170000);
    assert_eq!(same_node(&a, &b), same);
}
