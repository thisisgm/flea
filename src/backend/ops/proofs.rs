use super::valid_name;

#[kani::proof]
#[kani::unwind(8)]
fn accepted_leaf_cannot_escape_its_directory() {
    let bytes: [u8; 3] = kani::any();
    let len = kani::any_where(|len: &usize| *len <= bytes.len());
    let Ok(name) = std::str::from_utf8(&bytes[..len]) else { return };
    if valid_name(name) {
        assert!(!name.is_empty() && name != "." && name != "..");
        assert!(!name.as_bytes().contains(&b'/') && !name.as_bytes().contains(&0));
    }
}
