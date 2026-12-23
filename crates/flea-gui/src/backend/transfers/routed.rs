//! Transfers a plugin place runs, which the pane's own backend never answers.
use super::{kept, Transfers};
use flea::json::{field_str, field_str_array};

/// The destination a command names, and every path it reads or writes.
pub(super) fn named(line: &str) -> (String, Vec<String>) {
    let dest = field_str(line, "dest").unwrap_or_default();
    let mut paths = field_str_array(line, "paths");
    paths.extend(field_str(line, "path"));
    paths.push(dest.clone());
    paths.retain(|path| !path.is_empty());
    (dest, paths)
}

impl Transfers {
    /// `line` is the command a plugin place has just answered. Two plugins answer in any order, so its paths say which record ends.
    pub(crate) fn routed_done(&mut self, line: &str) {
        if kept(line).is_none() {
            return;
        }
        let (dest, paths) = named(line);
        let ended = self
            .sent
            .iter()
            .position(|sent| sent.routed && sent.dest == dest && sent.paths == paths);
        if let Some(index) = ended {
            self.sent.remove(index);
        }
    }
}
