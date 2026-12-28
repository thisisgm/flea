//! Windows stub for Linux fork/landlock jail (Quick Look runs in-process on Windows).
pub const READY: u8 = b'R';
pub const NO_LANDLOCK: u8 = b'K';
pub const SUCCEEDED: u8 = b'S';
pub const FAILED: u8 = b'F';
pub const NOT_STARTED: u8 = b'N';
pub const JOB_MACHINE: u8 = b'M';
pub const BAD_IMAGE: u8 = b'B';
pub const NO_CODEC: u8 = b'L';
pub const NO_SPACE: u8 = b'E';
pub const CANCEL: u8 = b'C';
pub const CANCELLED: u8 = b'X';
pub const CHILD_OK: i32 = 0;
pub const CHILD_REFUSED: i32 = 1;
pub const CHILD_MACHINE: i32 = 2;
pub const CHILD_NO_SPACE: i32 = 3;
pub const CHILD_BAD_IMAGE: i32 = 4;
pub const CHILD_NO_CODEC: i32 = 5;
pub const CHILD_JOB_MACHINE: i32 = 6;

pub fn forbid_dumping() {}
pub fn landlock_abi() -> Option<i64> {
    None
}
