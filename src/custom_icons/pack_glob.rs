pub(super) const MAX_PATTERN_BYTES: usize = 128;

pub(super) fn fold_glob(name: &str, folded: &mut String) {
    folded.clear();
    folded.reserve(name.len());
    if name.is_ascii() {
        folded.push_str(name);
        folded.make_ascii_lowercase();
        return;
    }
    // Both lowercase sigmas share one glob form regardless of adjacent wildcards.
    folded.extend(name.chars().flat_map(|ch| match ch {
        '\u{03C2}' => '\u{03C3}'.to_lowercase(),
        _ => ch.to_lowercase(),
    }));
}

pub(super) fn folder_pattern(key: &str) -> Option<String> {
    if key.len() > MAX_PATTERN_BYTES {
        return None;
    }
    let mut pattern = String::new();
    fold_glob(key, &mut pattern);
    let mut previous_star = false;
    pattern.retain(|ch| {
        let repeated = ch == '*' && previous_star;
        previous_star = ch == '*';
        !repeated
    });
    (pattern.len() <= MAX_PATTERN_BYTES).then_some(pattern)
}

pub(super) fn matches_pattern(pattern: &[u8], name: &[u8]) -> bool {
    let mut parts = pattern.split(|byte| *byte == b'*');
    let prefix = parts.next().unwrap_or_default();
    let Some(suffix) = parts.next_back() else {
        return name == prefix;
    };
    let Some(mut middle) = name
        .strip_prefix(prefix)
        .and_then(|name| name.strip_suffix(suffix))
    else {
        return false;
    };
    // The earliest end of each literal leaves the most room for later literals.
    let mut fallback = [0; MAX_PATTERN_BYTES];
    for part in parts {
        let Some(rest) = after_literal(middle, part, &mut fallback) else {
            return false;
        };
        middle = rest;
    }
    true
}

fn after_literal<'a>(
    name: &'a [u8],
    literal: &[u8],
    fallback: &mut [usize; MAX_PATTERN_BYTES],
) -> Option<&'a [u8]> {
    // KMP scans each literal and its share of the name in linear time with fixed stack storage.
    let mut matched = 0;
    for (index, &byte) in literal.iter().enumerate().skip(1) {
        while matched != 0 && literal[matched] != byte {
            matched = fallback[matched - 1];
        }
        matched += usize::from(literal[matched] == byte);
        fallback[index] = matched;
    }
    matched = 0;
    for (index, &byte) in name.iter().enumerate() {
        while matched != 0 && literal[matched] != byte {
            matched = fallback[matched - 1];
        }
        matched += usize::from(literal[matched] == byte);
        if matched == literal.len() {
            return Some(&name[index + 1..]);
        }
    }
    None
}
