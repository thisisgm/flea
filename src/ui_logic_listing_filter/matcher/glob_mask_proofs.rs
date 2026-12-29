use super::QuestionMask;
use std::mem::ManuallyDrop;

#[kani::proof]
#[kani::unwind(8)]
fn ascii_glob_packed_question_matches_a_literal_star() {
    // The compiled mask for a?b: bit 1 accepts every byte, including '*'.
    let mut word = [0b010; 128];
    word[usize::from(b'a')] |= 0b001;
    word[usize::from(b'A')] |= 0b001;
    word[usize::from(b'b')] |= 0b100;
    word[usize::from(b'B')] |= 0b100;
    let mask = ManuallyDrop::new(QuestionMask { words: vec![word], bytes: b"a?b".to_vec() });
    let last = kani::any_where(u8::is_ascii);
    let name = [b'*', b'A', b'*', last];
    let expected = last.eq_ignore_ascii_case(&b'b').then_some(1);
    assert_eq!(mask.find(&name, &mut []), expected);
}
