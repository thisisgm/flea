use flea::install_paths::install_share_dir_from;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

// The Quickshell entry, in its own directory so ui/qmldir's singletons stay off the startup path.
pub const ENTRY: &str = "boot/shell.qml";

// The ShellId pragmas in ui/boot/shell.qml and ui/boot/picker.qml; qsregistry prunes only these.
#[cfg(test)]
pub const SHELL_ID: &str = "flea";
#[cfg(test)]
pub const PICKER_SHELL_ID: &str = "fleapicker";

// Issue 216: names the entry file sought, since a package missing ui/boot reads as a missing dir.
#[cfg(test)]
pub fn missing_ui_message() -> String {
    format!(
        "flea: Flea's interface files are missing (/usr/share/flea/ui/{}). Reinstall flea.",
        ENTRY
    )
}

// The UI ships as data, so it is found the same way FLEA_BIN finds the binary.
pub fn ui_dir() -> Option<PathBuf> {
    ui_dir_for(
        std::env::current_exe().ok().as_deref(),
        std::env::var("FLEA_UI").ok().as_deref(),
        Path::new("/usr/share/flea"),
        Path::new("/usr/local/share/flea"),
    )
}

fn ui_dir_for(
    exe: Option<&Path>,
    manual: Option<&str>,
    packaged: &Path,
    local: &Path,
) -> Option<PathBuf> {
    data_dir_for(exe, manual, [packaged, local], "ui", ENTRY)
}

pub(crate) fn data_dir_for(
    exe: Option<&Path>,
    manual: Option<&str>,
    system: [&Path; 2],
    sub: &str,
    entry: &str,
) -> Option<PathBuf> {
    data_dir_with(exe, manual, system, sub, |path| path.join(entry).is_file())
}

fn data_dir_with(
    exe: Option<&Path>,
    manual: Option<&str>,
    system: [&Path; 2],
    sub: &str,
    has_entry: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    // An empty override would resolve the entry against the working directory.
    manual
        .filter(|value| !value.is_empty() && has_entry(Path::new(value)))
        .map(PathBuf::from)
        .or_else(|| install_share_dir_from(exe?, sub).filter(|path| has_entry(path)))
        .or_else(|| {
            let adjacent = exe?.parent()?.join(sub);
            has_entry(&adjacent).then_some(adjacent)
        })
        .or_else(|| {
            system
                .into_iter()
                .map(|dir| dir.join(sub))
                .find(|path| has_entry(path))
        })
        .or_else(|| {
            // The dev tree keeps data beside target/, so walk up from the binary.
            let dev = exe?.parent()?.parent()?.parent()?.join(sub);
            has_entry(&dev).then_some(dev)
        })
}

pub fn has_display() -> bool {
    ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

// Decodes %XX triplets in a file:// URI path; a malformed triplet passes through as literal text.
pub fn percent_decode(s: &str) -> String {
    String::from_utf8_lossy(&percent_decode_bytes(s)).into_owned()
}

// The raw bytes behind %XX triplets, for a name that need not be UTF-8.
pub fn percent_decode_bytes(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                out.push(hi << 4 | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// A relative argument made absolute and folded lexically, never above /, as g_file_new_for_commandline_arg reads one; anything else passes through.
pub fn commandline_path(arg: &str) -> String {
    if arg.starts_with('/') || arg.contains("://") {
        return arg.to_string();
    }
    let Ok(full) = crate::shelf::absolute(arg) else {
        return arg.to_string();
    };
    let trailing_slash = full.as_os_str().as_bytes().ends_with(b"/");
    let mut out = PathBuf::from("/");
    for component in full.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
            _ => {}
        }
    }
    if trailing_slash && out.as_os_str().len() > 1 {
        out.push("");
    }
    out.into_os_string()
        .into_string()
        .unwrap_or_else(|_| arg.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_missing_ui_message_names_the_entry_file_it_looked_for() {
        assert_eq!(
            missing_ui_message(),
            "flea: Flea's interface files are missing (/usr/share/flea/ui/boot/shell.qml). Reinstall flea."
        );
    }

    #[test]
    fn ui_dir_uses_the_first_candidate_with_a_regular_entry() -> std::io::Result<()> {
        use std::fs;

        let root = crate::backend::testdir::TestDir::new("ui-dir");
        let exe = root.join("prefix/bin/flea");
        fs::create_dir_all(root.join("prefix/bin"))?;
        fs::write(&exe, "")?;
        let bundled = root.join("prefix/share/flea/ui");
        let manual = root.join("manual");
        let packaged = root.join("system");
        let local = root.join("local");
        let adjacent = exe.parent().unwrap().join("ui");
        let dev = root.join("ui");
        for dir in [
            &bundled,
            &manual,
            &adjacent,
            &packaged.join("ui"),
            &local.join("ui"),
            &dev,
        ] {
            fs::create_dir_all(dir.join("boot"))?;
            fs::write(dir.join(ENTRY), "")?;
        }
        let resolve = |value| ui_dir_for(Some(&exe), value, &packaged, &local);
        assert_eq!(resolve(manual.to_str()).as_ref(), Some(&manual));
        let missing = root.join("missing");
        for value in [None, Some(""), missing.to_str()] {
            assert_eq!(resolve(value).as_ref(), Some(&bundled));
        }
        fs::remove_file(bundled.join(ENTRY))?;
        assert_eq!(resolve(None).as_ref(), Some(&adjacent));
        fs::create_dir(bundled.join(ENTRY))?;
        fs::remove_file(adjacent.join(ENTRY))?;
        assert_eq!(resolve(None), Some(packaged.join("ui")));
        fs::remove_file(packaged.join("ui").join(ENTRY))?;
        assert_eq!(resolve(None), Some(local.join("ui")));
        fs::remove_file(local.join("ui").join(ENTRY))?;
        assert_eq!(resolve(None), Some(dev));
        Ok(())
    }

    #[test]
    fn empty_data_overrides_cannot_select_the_working_directory() {
        let resolved = ["ui", "shelf"].map(|sub| {
            data_dir_with(
                None,
                Some(""),
                [Path::new("/system"), Path::new("/local")],
                sub,
                |path| path == Path::new(""),
            )
        });
        assert_eq!(resolved, [None, None], "FLEA_UI and FLEA_SHELF");
    }

    #[test]
    fn percent_decode_reads_the_normal_case() {
        assert_eq!(percent_decode("My%20Files"), "My Files");
        assert_eq!(percent_decode("plain"), "plain");
        assert_eq!(percent_decode("caf%C3%A9"), "caf\u{e9}");
    }

    #[test]
    fn a_literal_plus_is_not_decoded_to_a_space() {
        // RFC 3986 path decoding, not the application/x-www-form-urlencoded query rule: a file
        // literally named "a+b.txt" must round-trip, so only %XX triplets ever decode here.
        assert_eq!(percent_decode("a+b.txt"), "a+b.txt");
        assert_eq!(percent_decode("My%20Files+Archive"), "My Files+Archive");
    }

    #[test]
    fn a_malformed_triplet_passes_through_literally() {
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("100%2"), "100%2");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
    }

    // Sample file line: `//@ pragma ShellId flea` in ui/boot/shell.qml.
    fn shell_id_of(text: &str) -> Option<&str> {
        text.lines()
            .find_map(|line| line.trim_start().strip_prefix("//@ pragma ShellId "))
    }

    #[test]
    fn the_shell_ids_match_the_boot_pragmas() {
        assert_eq!(
            shell_id_of(include_str!("../ui/boot/shell.qml")),
            Some(SHELL_ID)
        );
        assert_eq!(
            shell_id_of(include_str!("../ui/boot/picker.qml")),
            Some(PICKER_SHELL_ID)
        );
    }

    // Relative cases read the cwd cargo gave the test, because changing it would race the other tests in the process.
    fn here() -> String {
        std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn a_dot_start_is_the_launch_directory() {
        assert_eq!(commandline_path("."), here());
    }

    #[test]
    fn a_relative_name_joins_the_launch_directory() {
        assert_eq!(commandline_path("./a"), format!("{}/a", here()));
        assert_eq!(commandline_path("a/b"), format!("{}/a/b", here()));
    }

    #[test]
    fn a_dot_dot_inside_a_relative_path_folds_lexically() {
        assert_eq!(commandline_path("a/../b"), format!("{}/b", here()));
    }

    #[test]
    fn a_leading_dot_dot_names_the_parent_of_the_launch_directory() {
        let cwd = std::env::current_dir().unwrap();
        let parent = cwd
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".to_string());
        assert_eq!(commandline_path(".."), parent);
        assert_eq!(
            commandline_path("../x"),
            format!("{}/x", parent.trim_end_matches('/'))
        );
    }

    #[test]
    fn dot_dot_never_climbs_above_the_root() {
        assert_eq!(commandline_path(&"../".repeat(64)), "/");
        assert_eq!(commandline_path(&format!("{}x", "../".repeat(64))), "/x");
    }

    #[test]
    fn an_absolute_path_passes_through_byte_for_byte() {
        for kept in [
            "/",
            "/etc/hostname",
            "/etc/",
            "/a/./b/../c",
            "//host/share",
            "/a//b/",
        ] {
            assert_eq!(commandline_path(kept), kept);
        }
    }

    #[test]
    fn a_uri_passes_through() {
        for kept in ["smb://host/share", "file://./a.png", "trash:///"] {
            assert_eq!(commandline_path(kept), kept);
        }
    }

    #[test]
    fn an_empty_argument_stays_empty() {
        assert_eq!(commandline_path(""), "");
    }

    #[test]
    fn a_relative_trailing_slash_is_kept_once() {
        assert_eq!(commandline_path("a/"), format!("{}/a/", here()));
        assert_eq!(commandline_path("a//"), format!("{}/a/", here()));
    }
}
