//! Byte-oriented MIME glob matching shared by custom actions and plugins.

/// Match a whole MIME kind, with `*` for zero or more bytes and `?` for one byte.
/// Patterns containing only stars and literals use O(pattern + value) time.
pub fn mime_match(pattern: &str, value: &str) -> bool {
    let (pattern, value) = (pattern.as_bytes(), value.as_bytes());
    let Some(first) = pattern.iter().copied().position(is_star) else {
        return fixed_match(pattern, value);
    };
    let after_first = &pattern[first + 1..];
    let Some((head, rest)) = value.split_at_checked(first) else {
        return false;
    };
    if !fixed_match(&pattern[..first], head) {
        return false;
    }
    let Some(last) = after_first.iter().copied().rposition(is_star) else {
        return fixed_suffix(after_first, rest);
    };
    let suffix = &after_first[last + 1..];
    let Some(suffix_start) = rest.len().checked_sub(suffix.len()) else {
        return false;
    };
    let (mut middle, tail) = rest.split_at(suffix_start);
    if !fixed_match(suffix, tail) {
        return false;
    }

    // The earliest end of each segment leaves the most room for later segments.
    for segment in after_first[..last].split(|&byte| is_star(byte)) {
        if segment.is_empty() {
            continue;
        }
        if segment.len() > middle.len() {
            return false;
        }
        let end = if segment.iter().copied().any(is_question) {
            question_end(segment, middle)
        } else {
            literal_end(segment, middle)
        };
        let Some(end) = end else {
            return false;
        };
        middle = &middle[end..];
    }
    true
}

fn fixed_suffix(pattern: &[u8], value: &[u8]) -> bool {
    value
        .len()
        .checked_sub(pattern.len())
        .is_some_and(|start| fixed_match(pattern, &value[start..]))
}

fn fixed_match(pattern: &[u8], value: &[u8]) -> bool {
    pattern.len() == value.len()
        && pattern.iter().zip(value).all(|(&p, &v)| {
            step();
            p == b'?' || p == v
        })
}

// KMP: each mismatch falls back to a shorter prefix without rereading input.
fn literal_end(segment: &[u8], value: &[u8]) -> Option<usize> {
    if let [byte] = *segment {
        return value.iter().position(|&v| equal(byte, v)).map(|i| i + 1);
    }

    let mut prefix = vec![0; segment.len()];
    let mut matched = 0;
    for (i, &byte) in segment.iter().enumerate().skip(1) {
        matched = advance(segment, &prefix, matched, byte);
        prefix[i] = matched;
    }
    matched = 0;
    for (i, &byte) in value.iter().enumerate() {
        matched = advance(segment, &prefix, matched, byte);
        if matched == segment.len() {
            return Some(i + 1);
        }
    }
    None
}

fn advance(segment: &[u8], prefix: &[usize], mut matched: usize, byte: u8) -> usize {
    loop {
        if equal(segment[matched], byte) {
            return matched + 1;
        }
        if matched == 0 {
            return 0;
        }
        matched = prefix[matched - 1];
    }
}

// Shift-And tracks all matching prefixes at once, with one word update per 64
// pattern bytes per input byte. Question marks are compatible with every byte.
fn question_end(segment: &[u8], value: &[u8]) -> Option<usize> {
    const BITS: usize = u64::BITS as usize;
    let words = segment.len().div_ceil(BITS);
    let mut literals = vec![[0u64; 256]; words];
    let mut questions = vec![0u64; words];
    for (i, &byte) in segment.iter().enumerate() {
        let mask = 1 << (i % BITS);
        if is_question(byte) {
            questions[i / BITS] |= mask;
        } else {
            literals[i / BITS][usize::from(byte)] |= mask;
        }
    }

    let mut active = vec![0u64; words];
    let last = words - 1;
    let accept = 1 << ((segment.len() - 1) % BITS);
    for (i, &byte) in value.iter().enumerate() {
        let mut carry = 1;
        for (active, (&questions, literals)) in
            active.iter_mut().zip(questions.iter().zip(&literals))
        {
            step();
            let shifted = (*active << 1) | carry;
            carry = *active >> (BITS - 1);
            *active = shifted & (questions | literals[usize::from(byte)]);
        }
        if active[last] & accept != 0 {
            return Some(i + 1);
        }
    }
    None
}

fn is_star(byte: u8) -> bool {
    equal(byte, b'*')
}

fn is_question(byte: u8) -> bool {
    equal(byte, b'?')
}

fn equal(left: u8, right: u8) -> bool {
    step();
    left == right
}

#[inline]
fn step() {
    #[cfg(test)]
    STEPS.update(|steps| steps.map(|steps| steps + 1));
}

#[cfg(test)]
thread_local! {
    static STEPS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn count_steps(run: impl FnOnce() -> bool) -> (bool, usize) {
    STEPS.set(Some(0));
    let matched = run();
    (matched, STEPS.replace(None).unwrap_or_default())
}
