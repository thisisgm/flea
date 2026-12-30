use super::same_metadata;
use super::super::proofs::identity;

#[kani::proof]
fn trash_claim_allows_only_an_inode_change() {
    let (a, b) = (identity(), identity());
    let same = (a.dev, a.size, a.mtime, a.nanos, a.mode)
        == (b.dev, b.size, b.mtime, b.nanos, b.mode);
    assert_eq!(same_metadata(&a, &b), same);
}
