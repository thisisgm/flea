use super::BWRAP_FLAGS;
use std::path::Path;

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

// Preserve host /bin and /lib directories on non-FHS layouts like NixOS where /bin/sh is not under /usr/bin.
pub(crate) fn bwrap_flags() -> Vec<&'static str> {
    bwrap_flags_for(is_symlink(Path::new("/bin")), is_symlink(Path::new("/lib")))
}

fn bwrap_flags_for(bin_is_symlink: bool, lib_is_symlink: bool) -> Vec<&'static str> {
    let mut flags = Vec::with_capacity(BWRAP_FLAGS.len());
    let mut i = 0;
    while i < BWRAP_FLAGS.len() {
        if i + 2 < BWRAP_FLAGS.len() && BWRAP_FLAGS[i] == "--symlink" {
            if BWRAP_FLAGS[i + 2] == "/bin" && !bin_is_symlink {
                flags.extend(["--ro-bind-try", "/bin", "/bin"]);
                i += 3;
                continue;
            }
            if BWRAP_FLAGS[i + 2] == "/lib" && !lib_is_symlink {
                flags.extend(["--ro-bind-try", "/lib", "/lib"]);
                i += 3;
                continue;
            }
        }
        flags.push(BWRAP_FLAGS[i]);
        i += 1;
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bwrap_flags_preserve_host_bin_and_lib_directories_on_non_fhs_layouts() {
        let fhs = bwrap_flags_for(true, true);
        assert_eq!(fhs.len(), BWRAP_FLAGS.len());
        assert!(fhs
            .windows(3)
            .any(|w| w == ["--symlink", "usr/bin", "/bin"]));
        assert!(fhs
            .windows(3)
            .any(|w| w == ["--symlink", "usr/lib", "/lib"]));

        let nixos = bwrap_flags_for(false, false);
        assert_eq!(nixos.len(), BWRAP_FLAGS.len());
        assert!(nixos
            .windows(3)
            .any(|w| w == ["--ro-bind-try", "/bin", "/bin"]));
        assert!(nixos
            .windows(3)
            .any(|w| w == ["--ro-bind-try", "/lib", "/lib"]));
        assert!(!nixos
            .windows(3)
            .any(|w| w == ["--symlink", "usr/bin", "/bin"]));
        assert!(!nixos
            .windows(3)
            .any(|w| w == ["--symlink", "usr/lib", "/lib"]));
    }
}
