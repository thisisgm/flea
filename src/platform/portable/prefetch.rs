//! Readahead hints are a Linux facility; every other system goes without them.
use std::path::{Path, PathBuf};

pub const LIST_ENV: &str = "FLEA_PREFETCH";
pub const SHELL_ENV: &str = "FLEA_PREFETCH_SHELL";

pub fn list_path() -> Option<PathBuf> {
    None
}
pub fn record_after_first_rows() {}
pub fn record_self_after_present(_list: PathBuf, _shell_pid: u32, _presented: bool) {}
pub fn first_rows_sent() {}
pub fn do_warm(_list: &Path) {}
pub fn warm_window(_list: Option<&Path>) {}
pub fn warm_libraries(_names: &[&str]) {}

pub mod helper {
    use std::path::{Path, PathBuf};
    pub struct Helper;
    impl Helper {
        pub fn start(_list: Option<PathBuf>, _binary: &Path) -> Option<Self> {
            None
        }
        pub fn pid(&self) -> i32 {
            0
        }
        pub fn tell_filter(&mut self, _disabled: &str) {}
    }
}
