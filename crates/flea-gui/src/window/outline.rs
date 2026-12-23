//! List folders share the pane's numbering, anchor restoration and ordinary backend list path.
use crate::{navigation::Command, pane::Kind, state::Shell, window::startup::View};
use flea::jsondoc::Json;
use flea::ui_logic_file_clipboard::{Folder, Opened};
use gpui::{Context, Pixels, Window};

#[path = "outline_undo.rs"]
mod undo;
pub(crate) use undo::Opening;

pub(crate) enum Input {
    /// Every marked folder, or the cursor's folder when no marked row is one.
    Key,
    /// A click on this row's mark: that folder alone, and the cursor stays where it was.
    Mark(usize),
}

/// An outline line waits for the re-list of the folder it was made for, and only that one.
pub(crate) struct Request {
    pub(super) folder: String,
    /// Names no `first`: the view can change while the line waits, so the list it stands in for names it.
    pub(super) line: String,
    pub(super) mode: bool,
    /// Opens rows, which switching the setting off refuses for as long as the line still waits.
    pub(super) open: bool,
}

/// Whether the view needs folders flat, and what the backend was last told; a new backend lists them open in place.
#[derive(Default)]
pub(crate) struct Mode {
    flat: bool,
    sent: bool,
    /// The folder owes a list even with the mode unchanged; the next list out pays it.
    relist: bool,
}

/// Settings > View "Open folders in place". Off keeps every close, so no folder is left stuck open.
pub(super) fn opens_in_place(settings: &Json) -> bool {
    settings.get("outline").and_then(Json::as_bool) != Some(false)
}

impl Shell {
    pub(crate) fn outline_action(
        &mut self,
        side: usize,
        open: bool,
        input: Input,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view != View::List
            || self.input_blocked(cx)
            || (open && !opens_in_place(&self.launch.settings.data))
        {
            return;
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.outline_request.is_some()
            || host.pane.busy()
            || host.recent.on
            || host.pane.state.search
            || host.filter.owner.up()
        {
            return;
        }
        let mut gate = host.nav.gate;
        let held = &host.pane.held;
        // A marked row outside the held window goes to the backend unchecked, which falls back to the anchor if none is a folder.
        let folder = |index: &usize| {
            held.row(*index)
                .is_none_or(|row| row.dir && row.link.is_none())
        };
        let changes = |index: &usize| held.row(*index).is_none_or(|row| row.open != open);
        let mut rows: Vec<usize> = match input {
            Input::Mark(row) => {
                gate.pointer_held = false;
                vec![row]
            }
            Input::Key => host.selected.clone(),
        };
        rows.retain(folder);
        if matches!(input, Input::Key) && rows.is_empty() {
            rows = vec![host.pane.cursor];
            rows.retain(folder);
        }
        rows.sort_unstable();
        rows.dedup();
        if gate.owned() || !rows.iter().any(changes) {
            return;
        }
        let anchor = host.pane.cursor;
        let list = rows
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        host.outline_used = true;
        host.outline_lone = (host.input.selection.is_lone() && host.selected.len() == 1)
            .then_some(host.pane.held.listing);
        host.outline_request = Some(Request {
            folder: host.pane.path().to_owned(),
            line: format!(
                "{{\"c\":\"outline\",\"rows\":[{list}],\"open\":{open},\"anchor\":{anchor},\"listing\":{}}}",
                host.pane.held.listing
            ),
            mode: false,
            open,
        });
        if !host.nav.outline_reread(&mut host.pane, &host.selected) {
            host.outline_request = None;
            host.outline_lone = None;
            return;
        }
        self.run_navigation(side, window, cx);
        cx.notify();
    }

    pub(crate) fn outline_hit(&self, side: usize, row: usize, x: Pixels) -> bool {
        if self.view != View::List {
            return false;
        }
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        if host.pane.busy() || host.recent.on || host.pane.state.search {
            return false;
        }
        let list = host.list.borrow();
        let metrics = list.drawn.metrics;
        // With the setting off a closed folder's mark is plain row; only an open one still takes the click.
        let Some(right) = list
            .drawn_rows
            .row(row)
            .filter(|facts| facts.open || opens_in_place(&self.launch.settings.data))
            .and_then(|facts| crate::list::outline::mark_target(&list.view, facts, &metrics))
        else {
            return false;
        };
        let left = list.drawn.bounds.origin.x;
        x >= left && x < left + gpui::px(right)
    }

    /// Whether this side's List may hold folders opened in place.
    pub(crate) fn outlined(&self, side: usize) -> bool {
        self.view == View::List
            && self.panes[side]
                .as_ref()
                .is_some_and(|host| host.outline_used && !host.recent.on && !host.pane.state.search)
    }

    /// The folder a paste from `row` lands in: one opened in place, else the pane's own; None while an outline has not read that row or its folder yet.
    pub(crate) fn paste_folder(&self, side: usize, row: Option<usize>) -> Option<Folder> {
        let host = self.panes[side].as_ref()?;
        let row = row.filter(|&row| {
            self.outlined(side) && row < host.pane.held.total && host.row_shown(row)
        });
        let nested = match row {
            Some(row) => crate::list::outline::paste_folder(host.pane.held.row(row)?),
            None => None,
        };
        let Some(name) = nested else {
            return Some(Folder {
                path: host.path.clone(),
                opened: None,
            });
        };
        let folder = host
            .pane
            .open_folders
            .iter()
            .find(|open| open.name == name)?;
        Some(Folder {
            path: crate::navigation::history::join(&host.path, name),
            opened: Some(Opened {
                listing: host.pane.held.listing,
                writable: folder.writable,
                identity: folder.identity,
            }),
        })
    }

    pub(crate) fn outline_mode(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..2 {
            let Some(host) = self.panes[side].as_mut().filter(|host| host.outline_used) else {
                continue;
            };
            host.outline_mode.flat = view != View::List;
            self.send_outline_mode(side, window, cx);
        }
    }

    /// Sends the mode a listing out had put off, once nothing owns the rows that its re-list renumbers.
    pub(in crate::window) fn settle_outline_mode(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panes[side]
            .as_ref()
            .is_some_and(|host| !host.nav.busy(&host.pane))
        {
            self.send_outline_mode(side, window, cx);
        }
    }

    /// The backend answers a mode with a second pair, and a swap takes one, so a folder on its way lands first.
    fn send_outline_mode(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        // The line goes with the re-read it asked for, or that one's names would still list the folder later.
        if host
            .outline_request
            .take_if(|request| request.mode)
            .is_some()
        {
            host.nav.discard_outline_reread();
        }
        let flat = host.outline_mode.flat;
        // A plugin place takes the pane's lines for itself, so the mode waits for a folder.
        // An open strip may still stand over the folder's own rows, and listing those again ends its session.
        // A row's own open or close still waiting goes first, and its landing sends the mode.
        if (flat == host.outline_mode.sent && !host.outline_mode.relist)
            || host.outline_request.is_some()
            || host.stopped
            || host.search.owner.active()
            || host.pane.state.search
            || host.pane.place().starts_with("plugin://")
        {
            return;
        }
        let line = format!("{{\"c\":\"outline\",\"enabled\":{}}}", !flat);
        // Recent is no folder, so the backend only keeps the mode there and lists nothing.
        if host.recent.on {
            match host.backend.as_ref().map(|backend| {
                let first = host.pane.first_count();
                backend.line(numbered(line, first, None))
            }) {
                Some(Ok(())) => host.outline_mode.sent = flat,
                Some(Err(error)) => {
                    host.stopped = true;
                    host.record_error(error, &self.locale);
                }
                None => {}
            }
            return;
        }
        // A folder that failed to list has no rows to list again; the next one that lands sends the mode.
        if host.pane.busy()
            || !host.pane.swap.sorts_out.is_empty()
            || !matches!(host.pane.state.kind, Kind::Ready | Kind::Empty)
        {
            return;
        }
        host.outline_request = Some(Request {
            folder: host.pane.path().to_owned(),
            line,
            mode: true,
            open: false,
        });
        // Another re-read still waiting for names gives way to this one, and is owed again if the view turns back.
        host.outline_mode.relist |= host.nav.awaits_names();
        if host.nav.outline_reread(&mut host.pane, &host.selected) {
            self.run_navigation(side, window, cx);
        } else {
            host.outline_request = None;
        }
    }
}

/// A line still waiting for its marks' names would list the folder under the strip now opening, so the exit lists it.
/// A row's open or close goes ahead of the strip's own lines, and the backend draws it with that later list.
pub(super) fn yield_to_strip(
    host: &mut super::pane::PaneHost,
    in_place: bool,
) -> Result<(), crate::backend::Failure> {
    let Some(request) = host.outline_request.take() else {
        return Ok(());
    };
    let own = host.nav.discard_outline_reread();
    host.nav.discard_anchor();
    host.outline_mode.relist |= !own || !request.mode;
    let backend = host
        .backend
        .as_ref()
        .filter(|backend| !request.mode && (in_place || !request.open) && !backend.plugin_active());
    let Some(backend) = backend else {
        return Ok(());
    };
    if request.open {
        host.outline_opening.sent(&request.folder, &request.line);
    }
    backend.line(deferred(request.line))
}

// Sample output: {"c":"outline","rows":[0],"open":false,"anchor":0,"listing":7,"defer":true}
fn deferred(mut line: String) -> String {
    line.insert_str(line.len() - 1, r#","defer":true"#);
    line
}

// An in-place open or close re-lists by identity; a lone mark stays the one a plain move carries.
pub(super) fn landed(host: &mut super::pane::PaneHost) -> Result<(), crate::backend::Failure> {
    if host
        .outline_lone
        .is_some_and(|left| left != host.pane.held.listing)
    {
        host.outline_lone = None;
        if let [row] = host.selected[..] {
            host.input.selection.only(&mut host.selected, row);
        }
    }
    let settled = host.outline_opening.landed(&host.pane);
    match &host.backend {
        Some(backend) if !settled.is_empty() => backend.line(undo::settle(&settled)),
        _ => Ok(()),
    }
}

pub(super) fn send_navigation(
    host: &mut super::pane::PaneHost,
    command: &Command,
    in_place: bool,
) -> Option<Result<(), crate::backend::Failure>> {
    let sent = send(host, command, in_place)?;
    if sent.is_ok() && matches!(command, Command::List(_) | Command::ListPaths(..)) {
        let paths = matches!(command, Command::ListPaths(..));
        host.outline_opening.listed(paths);
        host.outline_mode.relist = false;
    }
    Some(sent)
}

// Sample output: {"c":"outline","rows":[0],"open":true,"anchor":0,"listing":7,"first":350,"pickerGen":8}
/// An outline line stands in for a list, and the pane takes only the answer that echoes that list's number.
fn numbered(mut line: String, first: usize, number: Option<usize>) -> String {
    line.insert_str(line.len() - 1, &format!(",\"first\":{first}"));
    if let Some(number) = number {
        line.insert_str(line.len() - 1, &format!(",\"pickerGen\":{number}"));
    }
    line
}

fn send(
    host: &mut super::pane::PaneHost,
    command: &Command,
    in_place: bool,
) -> Option<Result<(), crate::backend::Failure>> {
    let request = match command {
        Command::List(listing) => host
            .outline_request
            .take()
            // Switched off while an open waited for its listing: the plain list goes instead.
            .filter(|request| in_place || !request.open)
            .map(|request| (request.folder == listing.path, request, listing)),
        // The backend holds paths from here on, so a line made for the folder before them never stands in for its list.
        Command::ListPaths(..) => {
            host.outline_request = None;
            None
        }
        _ => None,
    };
    let backend = host.backend.as_ref()?;
    match request {
        Some((true, request, listing)) => {
            // A plugin place opens no folder in the session an undo reaches, and numbers its listings itself.
            if request.open && !backend.plugin_active() {
                host.outline_opening.sent(&request.folder, &request.line);
            }
            let sent = backend.line(numbered(request.line, listing.first, listing.request));
            if request.mode && sent.is_ok() {
                host.outline_mode.sent = host.outline_mode.flat;
            }
            return Some(sent);
        }
        // A list of another folder drops a row toggle; a view switch still reaches the backend before it.
        Some((false, request, listing)) if request.mode => {
            if let Err(error) = backend.line(numbered(request.line, listing.first, None)) {
                return Some(Err(error));
            }
            host.outline_mode.sent = host.outline_mode.flat;
        }
        _ => {}
    }
    Some(backend.command(command))
}
