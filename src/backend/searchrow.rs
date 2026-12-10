use super::super::searchblocks::MAX_DIR_ID;
use super::super::searchnames::{Refusal, EMPTY};
use super::super::searchread::RowFlags;

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) name: u32,
    // Low 30 bits hold parent id (ROOT_ENCODED for EMPTY); top 2 bits hold RowFlags.
    parent_flags: u32,
}

const _: () = assert!(std::mem::size_of::<Row>() == 8);

impl Row {
    const PARENT_MASK: u32 = (1 << 30) - 1;
    const ROOT_ENCODED: u32 = Self::PARENT_MASK;
    const FLAG_SHIFT: u32 = 30;

    #[inline]
    pub(super) fn encode_parent(parent: u32) -> Result<u32, Refusal> {
        if parent == EMPTY {
            Ok(Self::ROOT_ENCODED)
        } else if parent <= MAX_DIR_ID {
            Ok(parent)
        } else {
            Err("capacity")
        }
    }

    #[inline]
    pub(super) fn new_with_encoded_parent(name: u32, encoded_parent: u32, flags: RowFlags) -> Self {
        debug_assert!(encoded_parent <= Self::PARENT_MASK);
        debug_assert!(flags.0 <= RowFlags::MASK);
        Self {
            name,
            parent_flags: encoded_parent
                | (u32::from(flags.0 & RowFlags::MASK) << Self::FLAG_SHIFT),
        }
    }

    pub(super) fn new(name: u32, parent: u32, flags: RowFlags) -> Result<Self, Refusal> {
        if flags.0 > RowFlags::MASK {
            return Err("capacity");
        }
        let encoded_parent = Self::encode_parent(parent)?;
        Ok(Self::new_with_encoded_parent(name, encoded_parent, flags))
    }

    #[inline]
    pub(super) fn parent(self) -> u32 {
        let raw = self.parent_flags & Self::PARENT_MASK;
        if raw == Self::ROOT_ENCODED {
            EMPTY
        } else {
            raw
        }
    }

    #[inline]
    pub(super) fn flags(self) -> RowFlags {
        RowFlags((self.parent_flags >> Self::FLAG_SHIFT) as u8)
    }

    #[inline]
    pub(super) fn set_flags(&mut self, flags: RowFlags) {
        debug_assert!(flags.0 <= RowFlags::MASK);
        self.parent_flags = (self.parent_flags & Self::PARENT_MASK)
            | (u32::from(flags.0 & RowFlags::MASK) << Self::FLAG_SHIFT);
    }
}
