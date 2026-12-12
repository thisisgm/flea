use std::ffi::{CString, OsStr};
use std::path::{Path, PathBuf};

pub fn find(name: &OsStr) -> Option<PathBuf> {
    find_in(name, std::env::var_os("PATH").as_deref())
}

// Sample input: "xclip" with PATH="/usr/local/bin:/usr/bin" searches those directories in order.
pub fn find_in(name: &OsStr, path: Option<&OsStr>) -> Option<PathBuf> {
    let program = Path::new(name);
    if program.is_absolute() {
        return executable(program).then(|| program.to_path_buf());
    }
    if name.is_empty() || name.as_encoded_bytes().contains(&b'/') {
        return None;
    }
    std::env::split_paths(path?)
        .map(|directory| directory.join(program))
        .find(|candidate| executable(candidate))
        .and_then(|candidate| std::path::absolute(candidate).ok())
}

fn executable(path: &Path) -> bool {
    path.is_file() && can_execute(path)
}

pub fn can_execute(path: &Path) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: path holds a valid NUL-terminated string for the duration of access.
    (unsafe { libc::access(path.as_ptr(), libc::X_OK) }) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn path_search_skips_a_file_the_owner_cannot_execute() {
        let fixture = TestDir::new("runtime-program");
        let first = fixture.dir("first");
        let second = fixture.dir("second");
        let unusable = fixture.executable("first/tool", b"#!/bin/sh\nexit 1\n", 0o641);
        let working = fixture.executable("second/tool", b"#!/bin/sh\nexit 0\n", 0o700);
        let path = std::env::join_paths([first, second]).unwrap();
        assert!(!can_execute(&unusable));
        assert_eq!(find_in(OsStr::new("tool"), Some(&path)), Some(working));
    }
}
