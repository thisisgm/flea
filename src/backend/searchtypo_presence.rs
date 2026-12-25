//! Bounded per-name character presence check for fallback typo distance.
use super::Letter;
use super::Scratch;

impl Scratch {
    pub(super) fn within_char_budget(
        &mut self,
        query: &[char],
        query_editable: &[bool],
        hay: &[Letter],
        budget: usize,
    ) -> bool {
        #[cfg(test)]
        {
            self.presence_steps = 0;
            let mut steps = 0usize;
            let ok = within_budget(query, query_editable, hay, budget, &mut self.hay_other, || {
                steps += 1;
            });
            self.presence_steps = steps;
            ok
        }
        #[cfg(not(test))]
        {
            within_budget(query, query_editable, hay, budget, &mut self.hay_other, || {})
        }
    }
}

// Every absent query position needs its own substitution or deletion, and literals cannot be edited.
// Builds ASCII and non-ASCII presence once per name so repeated query chars never rescan `hay`.
pub(super) fn within_budget(
    query: &[char],
    query_editable: &[bool],
    hay: &[Letter],
    budget: usize,
    other: &mut Vec<char>,
    mut on_step: impl FnMut(),
) -> bool {
    let mut ascii = 0u128;
    other.clear();
    for letter in hay {
        on_step();
        if letter.lower.is_ascii() {
            ascii |= 1u128 << (letter.lower as u8);
        } else {
            other.push(letter.lower);
        }
    }
    if !other.is_empty() {
        other.sort_unstable_by(|a, b| {
            on_step();
            a.cmp(b)
        });
        other.dedup();
    }
    let mut missing = 0;
    let mut last_other: Option<(char, bool)> = None;
    for (&q, &q_editable) in query.iter().zip(query_editable) {
        let present = if q.is_ascii() {
            on_step();
            (ascii & (1u128 << (q as u8))) != 0
        } else if let Some((_, hit)) = last_other.filter(|(c, _)| *c == q) {
            on_step();
            hit
        } else {
            let hit = if other.is_empty() {
                on_step();
                false
            } else {
                other
                    .binary_search_by(|c| {
                        on_step();
                        c.cmp(&q)
                    })
                    .is_ok()
            };
            last_other = Some((q, hit));
            hit
        };
        if !present {
            if !q_editable || missing == budget {
                return false;
            }
            missing += 1;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::{editable, Plan, Scratch};
    use crate::backend::searchmatch::Letter;

    fn make_hay(text: &str) -> Vec<Letter> {
        text.chars()
            .enumerate()
            .map(|(i, c)| Letter {
                lower: c,
                boundary: i == 0,
            })
            .collect()
    }

    #[test]
    fn repeated_long_query_against_long_hay_does_bounded_presence_work() {
        // 64 * "a" + "b" against 200 * "x" + "ab": naive per-position scan does 13,066 comparisons.
        let mut query = vec!['a'; 64];
        query.push('b');
        let mut hay_text = "x".repeat(200);
        hay_text.push_str("ab");
        let hay = make_hay(&hay_text);

        let plan = Plan::new(&query);
        let mut scratch = Scratch::default();
        let dist = plan.distance(&query, &hay, 2, &mut scratch);
        assert_eq!(dist, None, "name cannot match 65-char query within 2 edits");
        assert!(
            scratch.presence_steps <= hay.len() + query.len(),
            "expected linear presence work <= {}, got {}",
            hay.len() + query.len(),
            scratch.presence_steps
        );
        assert_eq!(scratch.presence_steps, hay.len() + query.len());
    }

    #[test]
    fn repeated_unicode_query_does_bounded_work_and_counts_every_missing_position() {
        let mut query = vec!['é'; 64];
        query.push('ü');
        let mut hay_text = "α".repeat(200);
        hay_text.push_str("éü");
        let hay = make_hay(&hay_text);

        let plan = Plan::new(&query);
        let mut scratch = Scratch::default();
        assert_eq!(plan.distance(&query, &hay, 2, &mut scratch), None);
        assert!(
            scratch.presence_steps < 2_500,
            "non-ASCII presence work must stay well below naive 13,066: got {}",
            scratch.presence_steps
        );

        // A single distinct missing editable char repeated 3 times must still count as 3 missing positions.
        let query_missing = vec!['z', 'z', 'z', 'é'];
        let editable_flags: Vec<bool> = query_missing.iter().map(|&c| editable(c)).collect();
        let mut other = Vec::new();
        assert!(
            !super::within_budget(&query_missing, &editable_flags, &hay, 2, &mut other, || {}),
            "3 repeated missing positions must exceed budget 2"
        );
        assert!(
            super::within_budget(&query_missing, &editable_flags, &hay, 3, &mut other, || {}),
            "3 repeated missing positions fit within budget 3"
        );

        // An absent non-editable literal must still reject immediately regardless of budget.
        let query_literal = vec!['é', '9'];
        let literal_flags: Vec<bool> = query_literal.iter().map(|&c| editable(c)).collect();
        assert!(
            !super::within_budget(&query_literal, &literal_flags, &hay, 2, &mut other, || {}),
            "missing literal cannot be edited"
        );
    }

    #[test]
    fn presence_check_matches_naive_scan_across_ascii_and_unicode() {
        let queries = [
            "café",
            "naïve-2",
            "aaaaab",
            "éééü",
            "αβγ1",
            "zzz",
        ];
        let hays = [
            "cafe",
            "café",
            "naïve-2.txt",
            "naive-2.txt",
            "xxxxab",
            "ααéü",
            "plain",
        ];
        let mut other = Vec::new();
        for q_str in queries {
            let query: Vec<char> = q_str.chars().collect();
            let q_ed: Vec<bool> = query.iter().map(|&c| editable(c)).collect();
            for h_str in hays {
                let hay = make_hay(h_str);
                for budget in 1..=3 {
                    let naive = {
                        let mut missing = 0;
                        let mut ok = true;
                        for (&q, &ed) in query.iter().zip(&q_ed) {
                            if !hay.iter().any(|l| l.lower == q) {
                                if !ed || missing == budget {
                                    ok = false;
                                    break;
                                }
                                missing += 1;
                            }
                        }
                        ok
                    };
                    let fast = super::within_budget(&query, &q_ed, &hay, budget, &mut other, || {});
                    assert_eq!(fast, naive, "q={q_str} hay={h_str} budget={budget}");
                }
            }
        }
    }
}
