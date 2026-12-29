use super::{identity, put_identity, ItemIdentity, ID_BYTES};

#[kani::proof]
#[kani::unwind(10)]
fn undo_list_preserves_all_identity_fields() {
    let was = ItemIdentity::from_parts(
        kani::any(), kani::any(), kani::any(), kani::any(), kani::any(), kani::any(), kani::any(),
    );
    let mut bytes = Vec::with_capacity(ID_BYTES);
    put_identity(&mut bytes, &was);
    assert_eq!(bytes.len(), ID_BYTES);
    assert!(identity(&bytes).is_some_and(|now| now.to_parts() == was.to_parts()));
}
