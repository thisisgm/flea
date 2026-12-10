use super::{searchbits, Index, Matcher, QueryScratch, RowGates, Rows, EMPTY};

#[derive(Default)]
pub(super) struct RowPlan {
    pub(super) parents: Vec<bool>,
    pub(super) candidates: Vec<u32>,
}

impl RowPlan {
    pub(super) fn prepare(
        &mut self,
        matcher: &Matcher,
        rows: Rows<'_>,
        index: &Index,
        scratch: &mut QueryScratch,
        gates: &RowGates<'_>,
    ) -> bool {
        self.parents.clear();
        let Rows::All(count) = rows else {
            return false;
        };
        if gates.needle_len == 0 || count != index.len() {
            return false;
        }
        let postings = index.postings.as_ref();
        self.parents.extend((0..index.blocks.len()).map(|dir| {
            let dir_bits = index.blocks.bits(dir as u32);
            gates.parent_possible(matcher, dir_bits)
                && postings.is_none_or(|postings| {
                    searchbits::possible(
                        matcher.bits,
                        dir_bits | postings.leaf_bits(dir),
                        gates.path_edits,
                    )
                })
        }));
        let Some(postings) = postings else {
            return false;
        };

        // A bounded probe keeps broad queries on the contiguous row scan.
        let limit = (count / 8).min(16_384);
        self.candidates.clear();
        for id in scratch.matched_names() {
            let posted = postings.rows(id as usize);
            if self.candidates.len() + posted.len() > limit {
                return false;
            }
            self.candidates.extend_from_slice(posted);
        }

        // A match can start in a parent even when its basename was rejected by the name pass.
        let mut visited = self.candidates.len();
        for (dir, eligible) in self.parents.iter_mut().enumerate() {
            if !*eligible {
                continue;
            }
            let dir = dir as u32;
            if gates.path_edits == 0 {
                let reach = scratch.reach(matcher, index, dir);
                if reach < matcher.prefix
                    || !searchbits::possible(
                        matcher.suffix_bits[reach],
                        postings.leaf_bits(dir as usize),
                        0,
                    )
                {
                    *eligible = false;
                    continue;
                }
            }
            let mut row = index.blocks.head(dir);
            while row != EMPTY {
                visited += 1;
                if visited > limit {
                    return false;
                }
                let entry = &index.rows[row as usize];
                if scratch.name(entry.name).is_none() {
                    self.candidates.push(row);
                }
                row = entry.next;
            }
        }
        self.candidates.sort_unstable();
        true
    }
}
