use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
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
    const EXECUTE_BITS: u32 = 0o111;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & EXECUTE_BITS != 0)
}
