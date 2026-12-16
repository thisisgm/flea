use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const FALLBACK_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];

// Resolve shared-mime-info files across XDG data dirs (for NixOS and custom installs) before FHS defaults.
pub fn read_mime_file(relative: &str) -> Option<String> {
    read_mime_file_in(
        relative,
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
    )
}

fn read_mime_file_in(
    relative: &str,
    data_home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
) -> Option<String> {
    mime_roots(data_home, data_dirs)
        .into_iter()
        .find_map(|root| std::fs::read_to_string(root.join(relative)).ok())
}

// Sample input: XDG_DATA_DIRS="/run/current-system/sw/share:/usr/share" yields both mime roots in order.
fn mime_roots(data_home: Option<&OsStr>, data_dirs: Option<&OsStr>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_share = |dir: PathBuf| {
        if !dir.is_absolute() {
            return;
        }
        let mime = dir.join("mime");
        if !roots.contains(&mime) {
            roots.push(mime);
        }
    };
    if let Some(home) = data_home.filter(|v| !v.is_empty()) {
        push_share(PathBuf::from(home));
    }
    if let Some(dirs) = data_dirs.filter(|v| !v.is_empty()) {
        for dir in std::env::split_paths(dirs) {
            push_share(dir);
        }
    }
    for dir in FALLBACK_DATA_DIRS {
        push_share(Path::new(dir).to_path_buf());
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_data_dirs_supplies_mime_files_ahead_of_fhs_fallback() {
        let root = std::env::temp_dir().join(format!("flea-mime-dirs-{}", std::process::id()));
        let share = root.join("nix-share");
        let mime = share.join("mime");
        std::fs::create_dir_all(&mime).unwrap();
        let file = mime.join("globs2");
        std::fs::write(&file, "50:text/x-nix:*.nix\n").unwrap();

        let got = read_mime_file_in("globs2", None, Some(share.as_os_str()));
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&mime);
        let _ = std::fs::remove_dir(&share);
        let _ = std::fs::remove_dir(&root);
        assert_eq!(got.as_deref(), Some("50:text/x-nix:*.nix\n"));
    }

    #[test]
    fn relative_entries_are_ignored_and_fallbacks_stay_deduplicated() {
        let roots = mime_roots(
            Some(OsStr::new("relative/home")),
            Some(OsStr::new("rel:/nix/store/demo/share:/usr/share")),
        );
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/nix/store/demo/share/mime"),
                PathBuf::from("/usr/share/mime"),
                PathBuf::from("/usr/local/share/mime"),
            ]
        );
    }
}
