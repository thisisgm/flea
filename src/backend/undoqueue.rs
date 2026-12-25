// A request kept for later, with what the checks on every newer request ask of it, read once so a long queue stays cheap.
use super::{rules, Scope};
use crate::backend::proto::Request;
use crate::json::{field_str, field_usize};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    Renumbers,
    NamesRows,
    WritesByPath,
    Undoes,
    NamesMenu,
    ReplacesMenu,
    AppliesMode,
}

pub(super) struct Waiting {
    pub(super) line: String,
    marks: Vec<Mark>,
    // The Permissions dialog that sent it.
    dialog: Option<usize>,
    // What a write changes, or None for a read.
    pub(super) scope: Option<Scope>,
}

impl Waiting {
    pub(super) fn new(request: &Request, line: &str, scope: Option<Scope>) -> Waiting {
        let marks = [
            (Mark::Renumbers, rules::renumbers(line)),
            (Mark::NamesRows, rules::names_rows(line)),
            (Mark::WritesByPath, rules::writes_by_path(line)),
            (Mark::Undoes, undoes(request, line)),
            (Mark::NamesMenu, names_menu(request, line)),
            (Mark::ReplacesMenu, replaces_menu(request, line)),
            (Mark::AppliesMode, dialog_op(request, line, "apply")),
        ];
        Waiting {
            line: line.to_string(),
            marks: marks
                .into_iter()
                .filter_map(|(mark, holds)| holds.then_some(mark))
                .collect(),
            dialog: matches!(request, Request::Permissions { .. }).then(|| dialog(line)),
            scope,
        }
    }

    pub(super) fn is(&self, mark: Mark) -> bool {
        self.marks.contains(&mark)
    }

    pub(super) fn of_dialog(&self, id: usize) -> bool {
        self.dialog == Some(id)
    }
}

fn op_is(line: &str, wanted: &[&str]) -> bool {
    field_str(line, "op").is_some_and(|op| wanted.contains(&op.as_str()))
}

fn undoes(request: &Request, line: &str) -> bool {
    matches!(request, Request::Undo)
        || (matches!(request, Request::Jobs { .. }) && op_is(line, &["undo"]))
}

pub(super) fn dialog(line: &str) -> usize {
    field_usize(line, "id").unwrap_or(0)
}

pub(super) fn dialog_op(request: &Request, line: &str, op: &str) -> bool {
    matches!(request, Request::Permissions { .. }) && op_is(line, &[op])
}

// Sent from a menu, so it means the selection that menu captured.
pub(super) fn names_menu(request: &Request, line: &str) -> bool {
    matches!(request, Request::MenuAction { .. })
        || field_usize(line, "menuId").is_some_and(|id| id != 0)
}

// Only one menu's selection is kept, and each of these drops it.
pub(super) fn replaces_menu(request: &Request, line: &str) -> bool {
    matches!(request, Request::MenuAction { .. }) && op_is(line, &["snapshot", "close"])
}
