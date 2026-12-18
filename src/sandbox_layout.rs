use std::path::Path;

/// Preserve a host directory or recreate its merged-/usr alias when present.
pub fn system_link(link: &'static str, target: &'static str) -> [&'static str; 3] {
    let symlink = std::fs::symlink_metadata(Path::new(link))
        .is_ok_and(|meta| meta.file_type().is_symlink());
    system_link_for(link, target, symlink)
}

pub fn system_link_for(
    link: &'static str,
    target: &'static str,
    symlink: bool,
) -> [&'static str; 3] {
    if symlink {
        ["--symlink", target, link]
    } else {
        ["--ro-bind-try", link, link]
    }
}
