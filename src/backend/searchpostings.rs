use super::{Index, Refusal, Row, EMPTY, PARALLEL_SCORE_AT};

// Row ids within each basename are stored in ascending order.
pub(super) struct Postings {
    name_rows_off: Vec<u32>,
    name_rows: Vec<u32>,
    leaf_bits: Vec<u64>,
    #[cfg(test)]
    drop_probe: Option<std::sync::Arc<()>>,
}

impl Postings {
    fn build(index: &Index) -> Result<Self, Refusal> {
        let mut name_rows_off = zeroed(index.names.len() + 1)?;
        let mut name_rows = zeroed(index.len())?;
        let mut leaf_bits = zeroed(index.blocks.len())?;
        for row in &index.rows {
            let parent = row.parent();
            name_rows_off[row.name as usize] += 1;
            if parent != EMPTY {
                leaf_bits[parent as usize] |= index.names.bits(row.name as usize);
            }
        }
        let mut end = 0;
        for offset in &mut name_rows_off {
            end += *offset;
            *offset = end;
        }
        // The end offsets serve as insertion cursors and become start offsets.
        for (id, row) in index.rows.iter().enumerate().rev() {
            let offset = &mut name_rows_off[row.name as usize];
            *offset -= 1;
            name_rows[*offset as usize] = id as u32;
        }
        Ok(Self {
            name_rows_off,
            name_rows,
            leaf_bits,
            #[cfg(test)]
            drop_probe: None,
        })
    }

    pub(super) fn rows(&self, name: usize) -> &[u32] {
        let Some(bounds) = self.name_rows_off.get(name..=name + 1) else {
            return &[];
        };
        &self.name_rows[bounds[0] as usize..bounds[1] as usize]
    }

    pub(super) fn leaf_bits(&self, dir: usize) -> u64 {
        self.leaf_bits.get(dir).copied().unwrap_or(0)
    }

    fn bytes(&self, allocated: bool) -> usize {
        let count = |len, capacity| if allocated { capacity } else { len };
        (count(self.name_rows_off.len(), self.name_rows_off.capacity())
            + count(self.name_rows.len(), self.name_rows.capacity()))
            * size_of::<u32>()
            + count(self.leaf_bits.len(), self.leaf_bits.capacity()) * size_of::<u64>()
    }
}

fn zeroed<T: Copy + Default>(len: usize) -> Result<Vec<T>, Refusal> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).map_err(|_| "allocation")?;
    values.resize(len, T::default());
    Ok(values)
}

impl Index {
    pub(crate) fn finish(&mut self) {
        self.names.finish();
        self.blocks.finish();
        self.rows.shrink_to_fit();
        if self.len() >= PARALLEL_SCORE_AT && self.partial != Some("cancelled") {
            self.postings = Postings::build(self).ok();
        }
        if self.len() >= PARALLEL_SCORE_AT {
            flea::heap::give_back();
        }
    }

    #[cfg(test)]
    pub(crate) fn track_postings_drop(&mut self) -> std::sync::Weak<()> {
        let postings = self.postings.as_mut().expect("settled postings");
        let probe = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&probe);
        postings.drop_probe = Some(probe);
        weak
    }

    pub(crate) fn bytes(&self, allocated: bool) -> usize {
        let count = |len, capacity| if allocated { capacity } else { len };
        std::mem::size_of::<Self>()
            + self.names.bytes(allocated)
            + self
                .postings
                .as_ref()
                .map_or(0, |postings| postings.bytes(allocated))
            + self.blocks.bytes(allocated)
            + self.frozen_bytes(allocated)
            + count(self.rows.len(), self.rows.capacity()) * std::mem::size_of::<Row>()
            + count(self.moves.len(), self.moves.capacity()) * std::mem::size_of::<(usize, usize)>()
    }
}
