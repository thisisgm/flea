//! The * and ? pattern test, the shortest stretch from the front of a name that satisfies it.

// A pattern matched against the front of hay, the shortest stretch that satisfies it; * takes any run and ? one char.
pub(super) fn glob_prefix(hay: &[char], pattern: &[char]) -> Option<usize> {
    let (mut h, mut p, mut star) = (0, 0, None::<(usize, usize)>);
    loop {
        super::super::steps(1);
        if p == pattern.len() {
            return Some(h);
        }
        if pattern[p] == '*' {
            star = Some((p, h));
            p += 1;
        } else if h < hay.len() && (pattern[p] == '?' || pattern[p] == hay[h]) {
            h += 1;
            p += 1;
        } else if let Some((at, from)) = star.filter(|(_, from)| *from < hay.len()) {
            star = Some((at, from + 1));
            p = at + 1;
            h = from + 1;
        } else {
            return None;
        }
    }
}

pub(super) struct AsciiGlob {
    parts: Vec<Part>,
    leading_star: bool,
}

struct Part {
    bytes: Vec<u8>,
    question: bool,
}

impl Part {
    fn find(&self, hay: &[u8]) -> Option<usize> {
        if self.question {
            hay.windows(self.bytes.len()).position(|window| {
                window.iter().zip(&self.bytes).all(|(a, b)| *b == b'?' || a.eq_ignore_ascii_case(b))
            })
        } else {
            super::find_ascii(hay, &self.bytes)
        }
    }
}

impl AsciiGlob {
    pub(super) fn new(query: &str) -> Self {
        let parts = query.split('*').filter(|part| !part.is_empty()).map(|part| Part {
            bytes: part.to_ascii_lowercase().into_bytes(),
            question: part.contains('?'),
        }).collect();
        Self { parts, leading_star: query.starts_with('*') }
    }

    pub(super) fn holds(&self, hay: &[u8]) -> bool {
        if let [part] = self.parts.as_slice()
            && !part.question
            && hay
                .get(hay.len().saturating_sub(part.bytes.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(&part.bytes))
        {
            return true;
        }
        self.exact(hay).is_some()
    }

    pub(super) fn exact(&self, hay: &[u8]) -> Option<super::Run> {
        let Some((first, rest)) = self.parts.split_first() else {
            return Some(super::Run { start: 0, len: 0 });
        };
        let at = first.find(hay)?;
        let end = at + first.bytes.len();
        let end = end + glob_prefix_ascii(&hay[end..], rest)?;
        let start = if self.leading_star { 0 } else { at };
        Some(super::Run { start, len: end - start })
    }
}

// Each part follows a star. Completing it at the earliest byte leaves every later match available.
fn glob_prefix_ascii(mut hay: &[u8], parts: &[Part]) -> Option<usize> {
    let len = hay.len();
    for part in parts {
        let at = part.find(hay)?;
        hay = &hay[at + part.bytes.len()..];
    }
    Some(len - hay.len())
}

#[cfg(test)]
mod tests {
    use super::{glob_prefix, AsciiGlob};

    #[test]
    fn glob_prefix_returns_shortest_matching_prefix() {
        for (pattern, name, expected) in [
            ("a*.txt", "a*b.txt", Some(7)),
            ("a*b", "a*cb", Some(4)),
            ("a*b", "a?bb", Some(3)),
            ("?", "*", Some(1)),
            ("?", "?", Some(1)),
            ("*", "*", Some(0)),
            ("*", "", Some(0)),
            ("*?", "*x", Some(1)),
            ("?*", "?*", Some(1)),
            ("**", "a*b", Some(0)),
            ("**b", "*bcb", Some(2)),
            ("**.rs*", "lib.rs.old", Some(6)),
            ("*?", "", None),
        ] {
            let hay: Vec<char> = name.chars().collect();
            let needle: Vec<char> = pattern.chars().collect();
            assert_eq!(
                glob_prefix(&hay, &needle),
                expected,
                "{pattern:?} against {name:?}"
            );
        }
    }

    fn shortest_prefix_by_table(hay: &[char], pattern: &[char]) -> Option<usize> {
        // Each cell says whether these two prefixes match in full.
        let mut matches = vec![vec![false; hay.len() + 1]; pattern.len() + 1];
        matches[0][0] = true;
        for (p, &token) in pattern.iter().enumerate() {
            matches[p + 1][0] = token == '*' && matches[p][0];
            for (h, &ch) in hay.iter().enumerate() {
                matches[p + 1][h + 1] = match token {
                    '*' => matches[p][h + 1] || matches[p + 1][h],
                    '?' => matches[p][h],
                    literal => literal == ch && matches[p][h],
                };
            }
        }
        matches[pattern.len()].iter().position(|&matched| matched)
    }

    fn short_words(max_len: usize) -> Vec<Vec<char>> {
        let mut words = vec![Vec::new()];
        let mut first = 0;
        for _ in 0..max_len {
            let end = words.len();
            for index in first..end {
                for ch in ['a', 'b', '*', '?'] {
                    let mut next = words[index].clone();
                    next.push(ch);
                    words.push(next);
                }
            }
            first = end;
        }
        words
    }

    #[test]
    fn glob_prefix_agrees_with_table_for_all_short_words() {
        let names: Vec<_> = short_words(5)
            .into_iter()
            .map(|name| {
                let bytes: Vec<_> = name.iter().map(|&c| (c as u8).to_ascii_uppercase()).collect();
                (name, bytes)
            })
            .collect();
        let patterns = short_words(4);
        let (mut disagreements, mut first) = (0, None);
        for pattern in &patterns {
            let ascii = AsciiGlob::new(&pattern.iter().collect::<String>());
            for (name, bytes) in &names {
                let expected = shortest_prefix_by_table(name, pattern);
                let actual = glob_prefix(name, pattern);
                let exact = (0..=name.len()).find_map(|start| {
                    glob_prefix(&name[start..], pattern)
                        .map(|len| super::super::Run { start, len })
                });
                assert_eq!(ascii.exact(bytes), exact, "{pattern:?} against {name:?}");
                assert_eq!(ascii.holds(bytes), exact.is_some());
                if actual != expected {
                    disagreements += 1;
                    first.get_or_insert((pattern, name, actual, expected));
                }
            }
        }
        assert_eq!(
            disagreements, 0,
            "first disagreement (pattern, name, actual, expected): {first:?}"
        );
    }
    #[test]
    fn wildcard_runs_preserve_case_folding_and_original_char_positions() {
        use super::super::{Matcher, Run};

        for (query, name, len) in [
            ("*.RS", "LIB.RS.old", 6),
            ("*.RS", "CAF\u{e9}.RS.old", 7),
            ("???", "x\u{130}", 2),
            ("*k", "\u{212a}", 1),
            ("*\u{3c2}", "A\u{3a3}", 2),
        ] {
            let mut matcher = Matcher::new(query).unwrap();
            assert!(matcher.holds(name), "{query:?} against {name:?}");
            assert_eq!(matcher.exact(name), Some(Run { start: 0, len }));
        }
    }

}
