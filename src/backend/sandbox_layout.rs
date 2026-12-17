use super::BWRAP_FLAGS;
use flea::sandbox_layout;

pub(crate) fn bwrap_flags() -> Vec<&'static str> {
    bwrap_flags_with(sandbox_layout::system_link)
}

fn bwrap_flags_with(
    layout: impl Fn(&'static str, &'static str) -> [&'static str; 3],
) -> Vec<&'static str> {
    let mut flags = Vec::with_capacity(BWRAP_FLAGS.len());
    let mut remaining = BWRAP_FLAGS;
    while let Some((flag, tail)) = remaining.split_first() {
        if let ["--symlink", target, link @ ("/bin" | "/lib"), rest @ ..] = remaining {
            flags.extend(layout(link, target));
            remaining = rest;
        } else {
            flags.push(*flag);
            remaining = tail;
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bwrap_flags_preserve_host_bin_and_lib_directories_on_non_fhs_layouts() {
        let fhs =
            bwrap_flags_with(|link, target| sandbox_layout::system_link_for(link, target, true));
        assert_eq!(fhs.len(), BWRAP_FLAGS.len());
        assert!(fhs
            .windows(3)
            .any(|w| w == ["--symlink", "usr/bin", "/bin"]));
        assert!(fhs
            .windows(3)
            .any(|w| w == ["--symlink", "usr/lib", "/lib"]));

        let nixos =
            bwrap_flags_with(|link, target| sandbox_layout::system_link_for(link, target, false));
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
