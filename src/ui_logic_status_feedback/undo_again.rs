//! Localized progress after a refused Undo, shared by the window and terminal.
use crate::{i18n::I18n, protocol::UndoProgress};

pub fn append(mut cause: String, progress: UndoProgress, catalog: &I18n) -> String {
    if progress.completed > 0 {
        let completed = catalog.locale().format_count(progress.completed.min(i64::MAX as usize) as i64);
        let total = progress.total.min(i64::MAX as usize) as i64;
        let count = catalog.trn_args("trash.done.restored", total, &[&completed]);
        cause.push(' ');
        cause.push_str(&count);
    }
    if progress.retry {
        cause.push_str(if progress.completed > 0 { " · " } else { " " });
        cause.push_str(&catalog.tr("feedback.undo.again"));
    }
    cause
}

#[cfg(test)]
#[path = "undo_again_tests.rs"]
mod tests;
