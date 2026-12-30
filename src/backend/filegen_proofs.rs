use super::differs;

#[kani::proof]
fn file_generation_change_requires_two_known_values() {
    let (was, now): (Option<u64>, Option<u64>) = kani::any();
    assert_eq!(differs(was, now), was.is_some() && now.is_some() && was != now);
}
