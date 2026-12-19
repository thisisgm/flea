//! Contents match lines held by listing until their rows present; an older gen never joins, and the drawn listing keeps its lines.
use super::{
    contents::{Block, Held},
    run, Search,
};
use flea::{
    protocol::RowFacts,
    ui_logic_file_search::{self as core, ContentsMatch, ContentsMatches, Kind, Scope},
};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Matches {
    r#gen: u64,
    newest: u64,
    // Keep the drawn window and the chunks of the window preceding its rows reply.
    assembling: Option<(u64, usize)>,
    lines: BTreeMap<(u64, usize), ContentsMatch>,
}

/// Where a block's location caption is read from: the scope root, home and scope of the standing session.
pub struct Place<'a> {
    pub root: &'a str,
    pub home: &'a str,
    pub scope: Scope,
}

impl Matches {
    /// Holds a batch of the session's newest gen; an older gen, or a listing older than one held, is refused.
    pub fn take(
        &mut self,
        batch: ContentsMatches,
        r#gen: u64,
        window_start: usize,
        drawn: (usize, usize, usize),
    ) -> bool {
        if batch.r#gen != r#gen
            || batch.r#gen < self.r#gen
            || (batch.r#gen == self.r#gen && batch.listing < self.newest)
        {
            return false;
        }
        let window = (batch.listing, window_start);
        let continues = batch.r#gen == self.r#gen
            && self.assembling == Some(window)
            && batch.start != window_start;
        self.r#gen = batch.r#gen;
        self.newest = batch.listing;
        self.assembling = Some(window);
        if !continues {
            let (listing, start, count) = drawn;
            let rows = start..start.saturating_add(count);
            self.lines
                .retain(|&(stamp, row), _| stamp == listing as u64 && rows.contains(&row));
        }
        self.lines.extend(
            batch
                .matches
                .into_iter()
                .map(|hit| ((batch.listing, hit.row), hit)),
        );
        true
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The match line of one row of the listing these lines belong to.
    pub fn line(&self, listing: usize, row: usize) -> Option<&ContentsMatch> {
        self.lines.get(&(listing as u64, row))
    }

    pub fn known_inoperable(&self, listing: usize, row: usize) -> bool {
        self.line(listing, row).is_some_and(|hit| !hit.operable)
    }

    pub fn inoperable_rows(&self, listing: usize) -> impl Iterator<Item = usize> + '_ {
        let listing = listing as u64;
        self.lines
            .range((listing, 0)..=(listing, usize::MAX))
            .filter_map(|(&(_, row), hit)| (!hit.operable).then_some(row))
    }

    /// Whether every one of `count` rows from `start` has its line from this listing.
    pub fn covers(&self, listing: usize, start: usize, count: usize) -> bool {
        count > 0 && (start..start + count).all(|row| self.line(listing, row).is_some())
    }

    /// The held rows as blocks, only when every row has its line from the same listing; else the old snapshot stays.
    pub fn blocks(
        &self,
        listing: usize,
        total: usize,
        start: usize,
        rows: &[RowFacts],
        place: &Place,
    ) -> Option<Held> {
        let blocks = rows
            .iter()
            .enumerate()
            .map(|(at, row)| {
                let hit = self.line(listing, start + at)?;
                Some(Block {
                    row: RowFacts {
                        name: core::base(&hit.path).to_owned(),
                        ..row.clone()
                    },
                    location: super::run::location(&hit.path, place.root, place.home, place.scope),
                    line_no: hit.line_no as u64,
                    line: hit.line.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Held {
            listing,
            total,
            start,
            blocks,
        })
    }
}

/// The match line Quick Look opens at: its number, its text and the typed run in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchLine {
    pub number: usize,
    pub text: String,
    pub run: Option<(usize, usize)>,
}

impl Search {
    pub fn match_line(&self, listing: usize, row: usize) -> Option<MatchLine> {
        let hit = self.matches.line(listing, row)?;
        Some(MatchLine {
            number: hit.line_no,
            text: hit.line.clone(),
            run: run::run_in(&hit.line, &self.session.query),
        })
    }

    /// A replay needs the newest generation's metadata and the same exact relative path as its row.
    pub(crate) fn cursor_match_ready(&self, listing: usize, index: usize, row: &RowFacts) -> bool {
        if !(self.active() && self.session.kind == Kind::Contents) {
            return true;
        }
        self.matches.r#gen == self.session.r#gen
            && self
                .matches
                .line(listing, index)
                .is_some_and(|hit| hit.operable && hit.path == row.name)
    }

    /// Contents actions require the producer's exact identity; ordinary rows have no contents metadata.
    pub fn operable(&self, listing: usize, row: usize) -> bool {
        self.matches.line(listing, row).map_or_else(
            || !(self.active() && self.session.kind == Kind::Contents),
            |hit| hit.operable,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(window: usize, row: usize, drawn: (usize, usize, usize), cache: &mut Matches) {
        let path = format!("{row}.txt");
        let hit = ContentsMatch {
            row,
            path_bytes: path.as_bytes().to_vec(),
            path,
            line_no: row + 1,
            line: format!("match {row}"),
            operable: true,
        };
        assert!(cache.take(
            ContentsMatches {
                r#gen: 1,
                listing: 9,
                start: row,
                matches: vec![hit],
            },
            1,
            window,
            drawn,
        ));
    }

    #[test]
    fn disjoint_windows_keep_only_drawn_and_assembling_metadata() {
        let mut cache = Matches::default();
        let mut drawn = (9, 0, 0);
        for start in (0..80).step_by(2).chain([0]) {
            chunk(start, start, drawn, &mut cache);
            if drawn.2 != 0 {
                assert!(cache.covers(9, drawn.1, drawn.2));
            }
            chunk(start, start + 1, drawn, &mut cache);
            assert!(cache.covers(9, start, 2));
            assert!(cache.lines.len() <= 4);
            drawn = (9, start, 2);
        }
        let restored = cache.line(9, 1).unwrap();
        assert_eq!(restored.path_bytes, b"1.txt");
        assert_eq!(restored.line_no, 2);
        assert_eq!(restored.line, "match 1");
    }
}
