//! Backend fuzzy-jump query over the full listing arena, returning matching row indices and best index.
use crate::backend::listing::Listing;
use crate::json::escape;
use flea::ui_logic_listing_filter::{fuzzy_jump, JumpMatches};
use std::fmt::Write;
use std::time::Instant;

const ROW_DIGITS: usize = 6;

fn format_line(
    query: &str,
    id: usize,
    total: usize,
    found: Option<&JumpMatches>,
    ms: f64,
) -> String {
    let count = found.map_or(0, |found| found.rows.len());
    let mut out = String::with_capacity(96 + query.len() + count * ROW_DIGITS);
    let _ = write!(
        out,
        "{{\"t\":\"fuzzyjumped\",\"id\":{id},\"query\":\"{}\",\"n\":{total},\"rows\":",
        escape(query)
    );
    match found {
        None => out.push_str("null,\"best\":null"),
        Some(found) => {
            out.push('[');
            for (i, &row) in found.rows.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{row}");
            }
            out.push(']');
            match found.best {
                Some(best) => {
                    let _ = write!(out, ",\"best\":{best}");
                }
                None => out.push_str(",\"best\":null"),
            }
        }
    }
    let _ = write!(out, ",\"ms\":{ms:.2}}}");
    out
}

/// Answer one fuzzy jump request against the active listing without filtering rows out.
pub fn answer(listing: &Listing, query: &str, id: usize) -> String {
    let started = Instant::now();
    let found = if query.is_empty() {
        None
    } else {
        fuzzy_jump(
            query,
            (0..listing.len()).map(|row| (row, listing.name(row))),
        )
    };
    format_line(
        query,
        id,
        listing.len(),
        found.as_ref(),
        started.elapsed().as_secs_f64() * 1000.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{field_usize, field_usize_array};

    #[test]
    fn empty_query_answers_null_rows_and_null_best() {
        let mut listing = Listing::new();
        listing.push("alpha.txt", false);
        let line = answer(&listing, "", 1);
        assert!(line.contains("\"t\":\"fuzzyjumped\""), "{line}");
        assert!(line.contains("\"rows\":null,\"best\":null"), "{line}");
    }

    #[test]
    fn fuzzy_jump_answers_ascending_rows_and_best_index() {
        let mut listing = Listing::new();
        for name in ["a_b_config.toml", "zebra.md", "about.md", "lib_ab.rs"] {
            listing.push(name, false);
        }
        let line = answer(&listing, "ab", 4);
        assert!(line.contains("\"t\":\"fuzzyjumped\""), "{line}");
        assert_eq!(field_usize(&line, "id"), Some(4));
        assert_eq!(field_usize(&line, "n"), Some(4));
        assert_eq!(field_usize_array(&line, "rows"), vec![0, 2, 3]);
        assert_eq!(field_usize(&line, "best"), Some(1));
    }

    #[test]
    fn no_match_answers_empty_rows_and_null_best() {
        let mut listing = Listing::new();
        listing.push("alpha.txt", false);
        let line = answer(&listing, "zzzzz", 2);
        assert_eq!(field_usize_array(&line, "rows"), Vec::<usize>::new());
        assert!(line.contains("\"best\":null"), "{line}");
    }
}
