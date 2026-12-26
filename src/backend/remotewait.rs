// Which requests wait while a write runs on a server: the ones that would run out of order with it or read half of it.
use super::queue::{dialog, dialog_op, names_menu, replaces_menu, Mark, Waiting};
use super::{rules, Ahead, Scope, State};
use crate::backend::collide;
use crate::backend::mountinfo::ByParent;
use crate::backend::opsdispatch::{menu_sources, resolve_rows, Ops};
use crate::backend::proto::Request;
use crate::backend::state::State as Shown;
use crate::json::{field_str, field_str_array, field_usize, field_usize_array};
use std::path::{Path, PathBuf};

// True when the line was kept for later. An undo out decides alone; otherwise the writes and inspections on servers do.
pub(crate) fn defer_if_needed(ops: &mut Ops, request: &Request, line: &str, st: &Shown) -> bool {
    if ops.undo.running() || !ops.undo.holding() {
        return ops.undo.defer_if_needed(request, line, st);
    }
    if rules::independent(request, line) {
        return false;
    }
    if matches!(request, Request::Quit) {
        return ops.undo.quit_waits();
    }
    if !ops.undo.rows_waiting() {
        ops.undo.drop_stale(request, st);
    }
    let scope = changes(ops, request, line, st);
    let waits = must_wait(ops, request, line, st, scope.as_ref());
    if waits {
        let waiting = Waiting::new(request, line, scope);
        ops.undo.queued.push_back(waiting);
    }
    waits
}

fn must_wait(ops: &Ops, request: &Request, line: &str, st: &Shown, scope: Option<&Scope>) -> bool {
    let undo = &ops.undo;
    if closes_inspection(undo, request, line) {
        return false;
    }
    // What follows a waiting view was asked of that view, and a waiting row means the rows shown now.
    if undo.any_waiting(Mark::Renumbers) || (rules::renumbers(line) && undo.rows_waiting()) {
        return true;
    }
    if rules::reads_listing(request) {
        return false;
    }
    if dialog_waits(undo, request, line) || menu_waits(undo, request, line) {
        return true;
    }
    // The folder's own watch reports what a waiting write changes in it, so browsing waits only for a write that is out.
    let browsing = matches!(request, Request::List { .. });
    let queued = undo.queued.iter().filter(|_| !browsing);
    let ahead = Ahead(
        undo.remote
            .iter()
            .map(|(_, scope)| scope)
            .chain(queued.filter_map(|waiting| waiting.scope.as_ref()))
            .collect(),
    );
    match scope {
        Some(scope) => ahead.meets(scope),
        None => ahead.reads(request, line, st) || reads_back(ops, &ahead, request, line, st),
    }
}

// One Permissions dialog sends its requests in turn, so each waits for the one before it, an inspection included.
// A new inspection takes the place of the item a waiting apply was reviewed on, so it waits for that apply.
fn dialog_waits(undo: &State, request: &Request, line: &str) -> bool {
    let id = dialog(line);
    matches!(request, Request::Permissions { .. })
        && (undo.inspecting.contains(&id)
            || undo.queued.iter().any(|waiting| waiting.of_dialog(id))
            || (dialog_op(request, line, "inspect") && undo.any_waiting(Mark::AppliesMode)))
}

// The close of a dialog still being read is answered with that inspection, so closing on many files queues nothing.
fn closes_inspection(undo: &State, request: &Request, line: &str) -> bool {
    let id = dialog(line);
    dialog_op(request, line, "close")
        && undo.inspecting.contains(&id)
        && !undo.queued.iter().any(|waiting| waiting.of_dialog(id))
}

// A menu's selection stays until every request sent from that menu has read it, and a newer menu's requests need its own.
fn menu_waits(undo: &State, request: &Request, line: &str) -> bool {
    (replaces_menu(request, line) && undo.any_waiting(Mark::NamesMenu))
        || (names_menu(request, line) && undo.any_waiting(Mark::ReplacesMenu))
}

// The reads that show what a write changed besides names: a mode or a tag.
fn reads_back(ops: &Ops, ahead: &Ahead<'_>, request: &Request, line: &str, st: &Shown) -> bool {
    match request {
        Request::Permissions { .. } => dialog_path(ops, line).is_some_and(|p| ahead.touches(&p)),
        Request::TagStates { .. } => named(ops, line, st).iter().any(|p| ahead.touches(p)),
        Request::MenuAction { .. } if field_str(line, "op").as_deref() == Some("tagstates") => {
            named(ops, line, st).iter().any(|p| ahead.touches(p))
        }
        _ => false,
    }
}

fn dialog_path(ops: &Ops, line: &str) -> Option<PathBuf> {
    match field_str(line, "path") {
        Some(path) => Some(flea::bytename::exact(path)),
        None => ops
            .permissions
            .held_path(field_usize(line, "id").unwrap_or(0)),
    }
}

// Every file a line names: by path, by row, or through the menu it was chosen in.
fn named(ops: &Ops, line: &str, st: &Shown) -> Vec<PathBuf> {
    let mut rows = field_usize_array(line, "rows");
    rows.extend(field_usize(line, "cursor"));
    let menu = field_usize(line, "menuId").or_else(|| {
        (field_str(line, "c").as_deref() == Some("menuaction")).then(|| field_usize(line, "id"))?
    });
    let menu = menu.unwrap_or(0);
    // A transfer runs on the selection its question captured, because its menu has closed by then.
    let chosen = match collide::Ask::parse(line) {
        ask if ask.id != 0 => {
            let dest = field_str(line, "dest").unwrap_or_default();
            let sources = collide::menu_sources(ops, menu, &dest, &ask).ok();
            sources.map(|(items, _)| items)
        }
        _ => menu_sources(ops, menu).ok().flatten(),
    };
    field_str_array(line, "paths")
        .into_iter()
        .chain(field_str(line, "path"))
        .chain(field_str(line, "cursorPath"))
        .chain(resolve_rows(Vec::new(), &rows, &st.base, &st.listing))
        .map(flea::bytename::exact)
        .chain(chosen.into_iter().flatten().map(|item| item.path))
        .collect()
}

// What a write changes, or None for a read. A write that names no file here, as an undo, touches everything.
fn changes(ops: &Ops, request: &Request, line: &str, st: &Shown) -> Option<Scope> {
    if !rules::is_write(request, line) {
        return None;
    }
    let (mut items, mut folders) = (named(ops, line, st), Vec::new());
    match request {
        Request::TrashBrowse { .. } | Request::Jobs { .. } => return Some(Scope::default()),
        // The shelf keeps its own sources.
        Request::Transfer { shelf, .. } if !shelf.is_empty() => return Some(Scope::default()),
        Request::MkDir { path, name, .. } | Request::NewFile { path, name, .. } => {
            items.clear();
            match name.is_empty() {
                true => folders.push(flea::bytename::exact(path)),
                false => items.push(beside(&flea::bytename::exact(path), name)),
            }
        }
        Request::Rename { path, to, .. } => {
            items.extend(flea::bytename::view(path).parent().map(|up| beside(up, to)));
        }
        Request::BulkRename { names, .. } => {
            let up = items
                .first()
                .and_then(|first| first.parent())
                .map(Path::to_path_buf);
            items.extend(
                up.iter()
                    .flat_map(|up| names.iter().map(|name| beside(up, name))),
            );
        }
        Request::Permissions { .. } => items.extend(dialog_path(ops, line)),
        Request::PasteImage(ask) => folders.push(flea::bytename::exact(ask.dest())),
        // Each of these makes files beside its sources under names only its worker knows.
        Request::Duplicate { .. }
        | Request::Convert { .. }
        | Request::PrintConvert(_)
        | Request::Archive { .. }
        | Request::Actions { .. } => {
            folders.extend(
                items
                    .iter()
                    .filter_map(|item| item.parent())
                    .map(Path::to_path_buf),
            );
        }
        _ => {}
    }
    folders.extend(
        field_str(line, "dest")
            .filter(|dest| !dest.is_empty())
            .map(flea::bytename::exact),
    );
    folders.dedup();
    let mut scope = Scope::default();
    items.iter().for_each(|item| scope.record(item));
    folders.iter().for_each(|folder| scope.record_dir(folder));
    if let Ok(table) = crate::backend::iomount::mount_table() {
        let mut servers = ByParent::new(table);
        items
            .iter()
            .chain(&folders)
            .for_each(|path| scope.record_mounts(path, &mut servers));
    }
    Some(scope)
}

fn beside(folder: &Path, name: &str) -> PathBuf {
    folder.join(flea::bytename::exact(name))
}
