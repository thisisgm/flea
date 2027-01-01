// Ordered move-pair bucket index with in-bucket cursor chasing.
use crate::backend::undo::ItemIdentity;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Pairs {
    pairs: Vec<(ItemIdentity, ItemIdentity)>,
    // Pair indexes by the (device, inode, kind) of their old identity, ascending; a match needs all three.
    by_item: HashMap<(u64, u64, u32), Vec<usize>>,
}

impl Pairs {
    pub(super) fn new<'a>(
        pairs: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
    ) -> Pairs {
        let pairs: Vec<_> = pairs
            .into_iter()
            .map(|(old, new)| (old.clone(), new.clone()))
            .collect();
        let mut by_item: HashMap<(u64, u64, u32), Vec<usize>> = HashMap::new();
        for (index, (old, _)) in pairs.iter().enumerate() {
            by_item.entry(old.parts()).or_default().push(index);
        }
        Pairs { pairs, by_item }
    }

    pub(super) fn names(&self, item: (u64, u64, u32)) -> bool {
        self.by_item.contains_key(&item)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    // A rewritten identity meets only the later pairs, advancing within the same bucket in O(1).
    pub(super) fn chase(
        &self,
        identity: &mut ItemIdentity,
        matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
    ) -> bool {
        let mut next = 0;
        let mut changed = false;
        let mut cursor: Option<((u64, u64, u32), usize)> = None;
        while let Some(candidates) = self.by_item.get(&identity.parts()) {
            let key = identity.parts();
            let start = match cursor {
                Some((prev, pos)) if prev == key => pos,
                _ => candidates.partition_point(|&index| index < next),
            };
            let mut found = None;
            for (offset, &index) in candidates[start..].iter().enumerate() {
                #[cfg(test)]
                crate::backend::undoprobe::candidate();
                if matches(identity, &self.pairs[index].0) {
                    found = Some((offset, index));
                    break;
                }
            }
            let Some((offset, index)) = found else { break };
            *identity = self.pairs[index].1.clone();
            next = index + 1;
            cursor = Some((key, start + offset + 1));
            changed = true;
        }
        changed
    }
}
