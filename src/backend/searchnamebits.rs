use super::super::searchbits::{set_bits, Unknown, CLASS_COUNT, LITERALS, UNKNOWN};
use super::{GroupMask, Refusal, GROUP_NAMES};

#[path = "searchnamebits_kernel.rs"]
mod kernel;

type Kernel = unsafe fn(&Group, &[usize], &[usize], usize) -> GroupMask;

// One vector per class, packed together for each 256-name group.
#[repr(align(32))]
struct Group([GroupMask; CLASS_COUNT + 1]);

fn population(mask: &GroupMask) -> u32 {
    mask.iter().map(|word| word.count_ones()).sum()
}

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
                for (count, word) in self.counts.iter_mut().zip(&prev.0[..CLASS_COUNT]) {
                    *count += population(word);
                }
            }
            self.groups.push(Group([[0; 4]; CLASS_COUNT + 1]));
        }
        let columns = &mut self.groups[group].0;
        let (word, lane) = (at / 64, 1 << (at % 64));
        if bits & UNKNOWN != 0 {
            columns[CLASS_COUNT][word] |= lane;
        }
        let mut known = bits & ((1u64 << CLASS_COUNT) - 1);
        while known != 0 {
            let class = known.trailing_zeros() as usize;
            known &= known - 1;
            columns[class][word] |= lane;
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
                self.counts[class] + tail.map_or(0, |group| population(&group.0[class]))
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
            kernel: kernel::detect(),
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
    kernel: Kernel,
}

impl Filter<'_> {
    pub(crate) fn word_group(&self, group: usize) -> GroupMask {
        let columns = &self.groups[group];
        if self.reject_known {
            return columns.0[CLASS_COUNT];
        }
        let (required, editable) = self.classes[..self.count].split_at(self.mandatory);
        // SAFETY: The kernel was selected for this CPU. All class indexes are in range.
        unsafe { (self.kernel)(columns, required, editable, self.budget) }
    }

    pub(crate) fn names(&self, group: usize, len: usize) -> impl Iterator<Item = usize> + use<> {
        self.word_group(group)
            .into_iter()
            .enumerate()
            .flat_map(|(word, bits)| set_bits(bits).map(move |at| word * 64 + at))
            .take_while(move |&at| at < len)
    }
}

#[cfg(test)]
#[path = "searchnamebits_kernel_tests.rs"]
mod tests;
