use super::super::searchbits::{set_bits, Unknown, CLASS_COUNT, LITERALS, UNKNOWN};
use super::{Refusal, GROUP_NAMES};

// One transposed word per class, packed together for each 64-name group.
type Group = [u64; CLASS_COUNT + 1];

pub(super) struct NameBits {
    groups: Vec<Group>,
    counts: [u32; CLASS_COUNT], // Excludes the open tail group.
}

impl NameBits {
    pub(super) fn new() -> Self {
        Self {
            groups: Vec::new(),
            counts: [0; CLASS_COUNT],
        }
    }

    pub(super) fn reserve_groups(&mut self, extra: usize) -> Result<(), Refusal> {
        self.groups.try_reserve(extra).map_err(|_| "allocation")
    }

    pub(super) fn insert(&mut self, id: usize, bits: u64) {
        let (group, at) = (id / GROUP_NAMES, id % GROUP_NAMES);
        if at == 0 {
            if let Some(prev) = self.groups.last() {
                for (count, &word) in self.counts.iter_mut().zip(&prev[..CLASS_COUNT]) {
                    *count += word.count_ones();
                }
            }
            self.groups.push([0; CLASS_COUNT + 1]);
        }
        let columns = &mut self.groups[group];
        let lane = 1 << at;
        if bits & UNKNOWN != 0 {
            columns[CLASS_COUNT] |= lane;
        }
        let mut known = bits & ((1u64 << CLASS_COUNT) - 1);
        while known != 0 {
            let class = known.trailing_zeros() as usize;
            known &= known - 1;
            columns[class] |= lane;
        }
    }

    pub(super) fn shrink_to_fit(&mut self) {
        self.groups.shrink_to_fit();
    }

    pub(super) fn bytes(&self, allocated: bool) -> usize {
        let groups = if allocated {
            self.groups.capacity()
        } else {
            self.groups.len()
        };
        groups * std::mem::size_of::<Group>()
    }

    pub(super) fn filter_unknown(&self, query: u64, budget: usize, unknown: Unknown) -> Filter<'_> {
        // A name without unknown bytes cannot hold a literal unknown, and pays one edit per unknown letter.
        let reject_known = unknown.literal > 0 || unknown.editable > budget;
        let budget = budget.saturating_sub(unknown.editable);
        let known = query & !UNKNOWN;
        let required = if budget == 0 { known } else { known & LITERALS };
        let editable = known & !required;
        let mut classes = [0; CLASS_COUNT];
        let mut count = 0;
        let mandatory = if reject_known {
            0
        } else {
            for class in set_bits(required).chain(set_bits(editable)) {
                classes[count] = class;
                count += 1;
            }
            let mandatory = required.count_ones() as usize;
            let tail = self.groups.last();
            let count_of = |class: usize| {
                self.counts[class] + tail.map_or(0, |group| group[class].count_ones())
            };
            // Start with the rarest classes to reject entire words early.
            classes[..mandatory].sort_unstable_by_key(|&class| count_of(class));
            classes[mandatory..count].sort_unstable_by_key(|&class| count_of(class));
            mandatory
        };
        Filter {
            groups: &self.groups,
            classes,
            count,
            mandatory,
            budget,
            reject_known,
        }
    }
}

pub(crate) struct Filter<'a> {
    groups: &'a [Group],
    classes: [usize; CLASS_COUNT],
    count: usize,
    mandatory: usize,
    budget: usize,
    reject_known: bool,
}

impl Filter<'_> {
    pub(crate) fn word(&self, group: usize) -> u64 {
        if self.reject_known {
            return self.groups[group][CLASS_COUNT];
        }
        let columns = &self.groups[group];
        let unknown = columns[CLASS_COUNT];
        let (required, editable) = self.classes[..self.count].split_at(self.mandatory);
        let mut present = u64::MAX;
        for &class in required {
            present &= columns[class];
            if present == 0 {
                return unknown;
            }
        }
        if editable.len() <= self.budget {
            return present | unknown;
        }

        // Each plane marks names missing at least one, two, or three distinct query letters.
        let (mut one, mut two, mut three) = (0, 0, 0);
        if self.budget == 1 {
            for &class in editable {
                let missing = !columns[class];
                two |= one & missing;
                one |= missing;
            }
            present &= !two;
        } else {
            for &class in editable {
                let missing = !columns[class];
                three |= two & missing;
                two |= one & missing;
                one |= missing;
            }
            present &= !three;
        }
        present | unknown
    }

    pub(crate) fn names(&self, group: usize, len: usize) -> impl Iterator<Item = usize> + use<> {
        set_bits(self.word(group)).take_while(move |&at| at < len)
    }
}
