//! The end of a refused Undo's sentence: how many items are back, and that Undo can be tried again.
use crate::i18n::I18n;

const AGAIN: &str = "; Undo can be tried again";
const BACK: &str = "; restored ";

/// Sample output: "already exists; restored 19 of 40 items; Undo can be tried again".
pub fn join(cause: &str, back: usize, all: usize) -> String {
    let cause = cause.trim_end_matches('.');
    if back == 0 {
        return format!("{cause}{AGAIN}");
    }
    format!("{cause}{BACK}{back} of {all} items{AGAIN}")
}

fn counted(message: &str) -> Option<(&str, i64, i64)> {
    let (cause, count) = message.rsplit_once(BACK)?;
    let (back, all) = count.strip_suffix(" items")?.split_once(" of ")?;
    Some((cause, back.parse().ok()?, all.parse().ok()?))
}

pub(super) fn clause(message: &str, catalog: &I18n) -> Option<String> {
    said(message, catalog, |cause| {
        super::errors::passthrough(cause).render(catalog)
    })
}

/// The whole message in the catalog's language, with `say` for the cause; None when it does not end this way.
pub fn said(message: &str, catalog: &I18n, say: impl Fn(&str) -> String) -> Option<String> {
    let rest = message.strip_suffix(AGAIN)?;
    let again = catalog.tr("feedback.undo.again");
    let Some((cause, back, all)) = counted(rest) else {
        return Some(format!("{} {again}", say(rest)));
    };
    let back = catalog.locale().format_count(back);
    let count = catalog.trn_args("trash.done.restored", all, &[&back]);
    Some(format!("{} {count} · {again}", say(cause)))
}

#[cfg(test)]
#[path = "undo_again_tests.rs"]
mod tests;
