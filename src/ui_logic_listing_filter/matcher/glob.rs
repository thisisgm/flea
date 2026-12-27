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

#[cfg(test)]
mod tests {
    use super::glob_prefix;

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
        let names = short_words(5);
        let patterns = short_words(4);
        let (mut disagreements, mut first) = (0, None);
        for pattern in &patterns {
            for name in &names {
                let expected = shortest_prefix_by_table(name, pattern);
                let actual = glob_prefix(name, pattern);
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
}
