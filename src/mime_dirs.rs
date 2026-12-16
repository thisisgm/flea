use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const FALLBACK_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];

// Resolve an individual shared-mime-info file (such as <mime>.xml) from highest to lowest priority.
pub fn read_mime_file(relative: &str) -> Option<String> {
    read_mime_file_in(
        relative,
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
    )
}

// Read every existing copy of an aggregate MIME table from highest to lowest priority.
pub fn read_mime_files_high_to_low(relative: &str) -> Vec<String> {
    read_mime_files_in(
        relative,
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
        true,
    )
}

// Read every existing copy of an aggregate MIME table from lowest to highest priority.
pub fn read_mime_files_low_to_high(relative: &str) -> Vec<String> {
    read_mime_files_in(
        relative,
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
        false,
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

fn read_mime_files_in(
    relative: &str,
    data_home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
    high_to_low: bool,
) -> Vec<String> {
    let mut roots = mime_roots(data_home, data_dirs);
    if !high_to_low {
        roots.reverse();
    }
    roots
        .into_iter()
        .filter_map(|root| std::fs::read_to_string(root.join(relative)).ok())
        .collect()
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
    use crate::backend::testdir::TestDir;

    #[test]
    fn aggregate_reads_preserve_both_user_and_system_tables_in_order() {
        let root = TestDir::new("mime-dirs-merge");
        let home_share = root.join("home-share");
        let sys_share = root.join("sys-share");
        std::fs::create_dir_all(home_share.join("mime")).unwrap();
        std::fs::create_dir_all(sys_share.join("mime")).unwrap();
        std::fs::write(
            home_share.join("mime/globs2"),
            "50:application/x-abc:*.abc\n",
        )
        .unwrap();
        std::fs::write(sys_share.join("mime/globs2"), "50:image/png:*.png\n").unwrap();

        let hi = read_mime_files_in(
            "globs2",
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
            true,
        );
        assert!(hi.len() >= 2);
        assert_eq!(hi[0], "50:application/x-abc:*.abc\n");
        assert_eq!(hi[1], "50:image/png:*.png\n");

        let lo = read_mime_files_in(
            "globs2",
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
            false,
        );
        let tail = &lo[lo.len() - 2..];
        assert_eq!(tail[0], "50:image/png:*.png\n");
        assert_eq!(tail[1], "50:application/x-abc:*.abc\n");
    }

    #[test]
    fn xml_lookup_prefers_highest_priority_root() {
        let root = TestDir::new("mime-dirs-xml");
        let home_share = root.join("home-share");
        let sys_share = root.join("sys-share");
        std::fs::create_dir_all(home_share.join("mime/text")).unwrap();
        std::fs::create_dir_all(sys_share.join("mime/text")).unwrap();
        std::fs::write(
            home_share.join("mime/text/x-nix.xml"),
            "<comment>Custom</comment>",
        )
        .unwrap();
        std::fs::write(
            sys_share.join("mime/text/x-nix.xml"),
            "<comment>System</comment>",
        )
        .unwrap();

        let got = read_mime_file_in(
            "text/x-nix.xml",
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
        );
        assert_eq!(got.as_deref(), Some("<comment>Custom</comment>"));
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
