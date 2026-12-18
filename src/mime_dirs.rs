use crate::backend::regfile::read_text;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const FALLBACK_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];
// Real shared-mime-info tables are ~60 KiB and per-type XML files are a few KiB.
const MAX_TABLE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 256 * 1024;

// Resolve an individual shared-mime-info file (such as <mime>.xml) from highest to lowest priority.
pub fn read_mime_file(relative: &str) -> Option<String> {
    read_mime_file_in(
        relative,
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
        MAX_XML_BYTES,
    )
}

// Read every existing copy of an aggregate MIME table from highest to lowest priority.
pub fn read_mime_files_high_to_low(relative: &str) -> Vec<String> {
    read_mime_files_in(
        relative,
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
        true,
        MAX_TABLE_BYTES,
    )
}

// Read every existing copy of an aggregate MIME table from lowest to highest priority.
pub fn read_mime_files_low_to_high(relative: &str) -> Vec<String> {
    read_mime_files_in(
        relative,
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("XDG_DATA_DIRS").as_deref(),
        false,
        MAX_TABLE_BYTES,
    )
}

fn read_mime_file_in(
    relative: &str,
    home: Option<&OsStr>,
    data_home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
    limit: u64,
) -> Option<String> {
    mime_roots(home, data_home, data_dirs)
        .into_iter()
        .find_map(|root| read_text(&root.join(relative), limit).ok())
}

fn read_mime_files_in(
    relative: &str,
    home: Option<&OsStr>,
    data_home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
    high_to_low: bool,
    limit: u64,
) -> Vec<String> {
    let mut roots = mime_roots(home, data_home, data_dirs);
    if !high_to_low {
        roots.reverse();
    }
    roots
        .into_iter()
        .filter_map(|root| read_text(&root.join(relative), limit).ok())
        .collect()
}

// Sample input: XDG_DATA_DIRS="/run/current-system/sw/share:/usr/share" yields both mime roots in order.
fn mime_roots(
    home: Option<&OsStr>,
    data_home: Option<&OsStr>,
    data_dirs: Option<&OsStr>,
) -> Vec<PathBuf> {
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
    let explicit_home = data_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    if let Some(dir) = explicit_home {
        push_share(dir);
    } else if let Some(user_home) = home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        push_share(user_home.join(".local/share"));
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
    use crate::backend::fifotest::{mkfifo, within};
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
            None,
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
            true,
            MAX_TABLE_BYTES,
        );
        assert!(hi.len() >= 2);
        assert_eq!(hi[0], "50:application/x-abc:*.abc\n");
        assert_eq!(hi[1], "50:image/png:*.png\n");

        let lo = read_mime_files_in(
            "globs2",
            None,
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
            false,
            MAX_TABLE_BYTES,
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
            None,
            Some(home_share.as_os_str()),
            Some(sys_share.as_os_str()),
            MAX_XML_BYTES,
        );
        assert_eq!(got.as_deref(), Some("<comment>Custom</comment>"));
    }

    #[test]
    fn relative_entries_are_ignored_and_fallbacks_stay_deduplicated() {
        let roots = mime_roots(
            None,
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

    #[test]
    fn unset_or_empty_data_home_falls_back_to_home_local_share() {
        for data_home in [
            None,
            Some(OsStr::new("")),
            Some(OsStr::new("relative/data")),
        ] {
            let roots = mime_roots(
                Some(OsStr::new("/home/demo")),
                data_home,
                Some(OsStr::new("/nix/store/demo/share")),
            );
            assert_eq!(
                roots,
                vec![
                    PathBuf::from("/home/demo/.local/share/mime"),
                    PathBuf::from("/nix/store/demo/share/mime"),
                    PathBuf::from("/usr/local/share/mime"),
                    PathBuf::from("/usr/share/mime"),
                ]
            );
        }
    }

    #[test]
    fn fifo_and_oversized_mime_files_are_skipped_without_blocking() {
        let root = TestDir::new("mime-dirs-bounds");
        let user_share = root.join("user-share");
        let sys_share = root.join("sys-share");
        std::fs::create_dir_all(user_share.join("mime/text")).unwrap();
        std::fs::create_dir_all(sys_share.join("mime/text")).unwrap();

        mkfifo(&user_share.join("mime/globs2"));
        mkfifo(&user_share.join("mime/text/x-fifo.xml"));
        std::fs::write(sys_share.join("mime/globs2"), "50:image/png:*.png\n").unwrap();
        std::fs::write(
            sys_share.join("mime/text/x-fifo.xml"),
            "<comment>System</comment>",
        )
        .unwrap();

        let u1 = user_share.clone();
        let s1 = sys_share.clone();
        let tables = within("read_mime_files_fifo", move || {
            read_mime_files_in(
                "globs2",
                None,
                Some(u1.as_os_str()),
                Some(s1.as_os_str()),
                true,
                64,
            )
        });
        assert_eq!(
            tables.first().map(String::as_str),
            Some("50:image/png:*.png\n")
        );

        let u2 = user_share.clone();
        let s2 = sys_share.clone();
        let xml = within("read_mime_xml_fifo", move || {
            read_mime_file_in(
                "text/x-fifo.xml",
                None,
                Some(u2.as_os_str()),
                Some(s2.as_os_str()),
                64,
            )
        });
        assert_eq!(xml.as_deref(), Some("<comment>System</comment>"));

        std::fs::write(user_share.join("mime/aliases"), "a".repeat(128)).unwrap();
        std::fs::write(sys_share.join("mime/aliases"), "image/heic image/heif\n").unwrap();
        let aliases = read_mime_files_in(
            "aliases",
            None,
            Some(user_share.as_os_str()),
            Some(sys_share.as_os_str()),
            true,
            64,
        );
        assert_eq!(
            aliases.first().map(String::as_str),
            Some("image/heic image/heif\n")
        );

        std::fs::write(user_share.join("mime/text/x-big.xml"), "x".repeat(128)).unwrap();
        std::fs::write(
            sys_share.join("mime/text/x-big.xml"),
            "<comment>Small</comment>",
        )
        .unwrap();
        let big_xml = read_mime_file_in(
            "text/x-big.xml",
            None,
            Some(user_share.as_os_str()),
            Some(sys_share.as_os_str()),
            64,
        );
        assert_eq!(big_xml.as_deref(), Some("<comment>Small</comment>"));
    }
}
