use crate::json::escape;
use flea::bytename::ExactText as _;
use std::path::Path;

// The one unsolicited line: the listed directory is no longer what the listing answered with.
pub fn changed_line(path: &Path) -> String {
    format!(
        r#"{{"t":"changed","path":"{}"}}"#,
        escape(&path.exact_text())
    )
}

// Sample output: {"t":"unmounted","path":"/media/stick","parent":"/media"}; parent is nearest existing.
pub fn unmounted_line(path: &Path, parent: &Path) -> String {
    format!(
        r#"{{"t":"unmounted","path":"{}","parent":"{}"}}"#,
        escape(&path.exact_text()),
        escape(&parent.exact_text())
    )
}

// Sample output: {"t":"gone","path":"/w/p/open-me","parent":"/w"}; the folder was deleted or moved away, parent is nearest existing.
pub fn gone_line(path: &Path, parent: &Path) -> String {
    format!(
        r#"{{"t":"gone","path":"{}","parent":"{}"}}"#,
        escape(&path.exact_text()),
        escape(&parent.exact_text())
    )
}

// Climbs until exists() holds, so an ejected stick lands on its mountpoint's parent, never /.
pub fn nearest_parent(path: &Path, exists: impl Fn(&Path) -> bool) -> std::path::PathBuf {
    let mut at = path.to_path_buf();
    loop {
        if exists(&at) {
            return at;
        }
        match at.parent() {
            Some(p) if p != at => at = p.to_path_buf(),
            _ => return std::path::PathBuf::from("/"),
        }
    }
}
