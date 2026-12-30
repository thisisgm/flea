use super::{IdentityParts, ItemIdentity};

fn from_parts(parts: IdentityParts) -> ItemIdentity {
    let (dev, ino, kind, len, mtime, changed, born) = parts;
    ItemIdentity::from_parts(dev, ino, kind, len, mtime, changed, born)
}

#[kani::proof]
fn undo_identity_round_trips_and_matches_exactly() {
    let a: IdentityParts = kani::any();
    let b: IdentityParts = kani::any();
    let was = from_parts(a);
    let now = from_parts(b);
    assert_eq!(was.to_parts(), a);
    let (dev, ino, kind, len, mtime, changed, born) = a;
    let same_birth = born.is_none() || b.6.is_none() || born == b.6;
    let same_node = (dev, ino, kind) == (b.0, b.1, b.2) && same_birth;
    let unedited = same_node && len == b.3 && mtime == b.4;
    assert_eq!(was.same_item(&now), same_node);
    assert_eq!(was.unedited(&now), unedited);
    assert_eq!(was.unchanged_for_move(&now), unedited && changed == b.5);
}
