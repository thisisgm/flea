//! Localized progress after a refused Undo, shared by the window and terminal.
use crate::{i18n::I18n, protocol::UndoProgress};

pub fn detail(progress: UndoProgress, catalog: &I18n) -> String {
    let mut detail = String::new();
    if progress.completed > 0 {
        let completed = catalog.locale().format_count(progress.completed.min(i64::MAX as usize) as i64);
        let total = progress.total.min(i64::MAX as usize) as i64;
        detail = catalog.trn_args("trash.done.restored", total, &[&completed]);
        finish_sentence(&mut detail, catalog);
    }
    if progress.retry {
        if !detail.is_empty() {
            detail.push(' ');
        }
        detail.push_str(&catalog.tr("feedback.undo.again"));
    }
    detail
}

pub fn append(mut cause: String, progress: UndoProgress, catalog: &I18n) -> String {
    let detail = detail(progress, catalog);
    if !detail.is_empty() {
        finish_sentence(&mut cause, catalog);
        cause.push(' ');
        cause.push_str(&detail);
    }
    cause
}

fn finish_sentence(text: &mut String, catalog: &I18n) {
    if !text.ends_with(['.', '。', '!', '?', '！', '？', '؟', '।', '။', '።', '۔']) {
        let language = catalog.language().split('-').next().unwrap_or("");
        text.push(match language {
            "ja" | "zh" => '。',
            "bn" | "hi" => '।',
            "my" => '။',
            "am" => '።',
            "ur" => '۔',
            _ => '.',
        });
    }
}

#[cfg(test)]
#[path = "undo_again_tests.rs"]
mod tests;
