use super::Text;
use crate::jsondoc::Json;
use flea::protocol::UndoProgress;

pub(in crate::tui) fn refused(kind: &str, message: &str, reply: &Json) -> Text {
    let label = if crate::tui::batch::both_names(kind) { "rename" } else { kind };
    let parts = vec![format!("{label}: ").into(), Text::Cause(message.into())];
    match reply.get("undo").and_then(undo_progress) {
        Some(progress) => Text::UndoError(parts, progress),
        None => Text::Joined(parts),
    }
}

fn undo_progress(value: &Json) -> Option<UndoProgress> {
    let count = |field| match value.get(field)? {
        Json::Num(number) => number.parse().ok(),
        _ => None,
    };
    UndoProgress::checked(
        value.get("retry")?.as_bool()?,
        count("completed")?,
        count("total")?,
    )
}
