//! A created neighbour item may take focus only while its request's pane state remains current.
use crate::{
    g2::context_menus::join::{identity, Chosen},
    navigation::CreationTarget,
    state::Shell,
    window::navigate::Step,
};
use flea::json::escape;
use gpui::{Context, Window};
use std::collections::VecDeque;

const MAX_PENDING_CREATIONS: usize = 64;

struct Origin {
    request: u64,
    kind: &'static str,
    parent: String,
    identity: String,
    background: bool,
    outline: Option<OutlineOrigin>,
}

#[derive(PartialEq)]
struct OutlineOrigin {
    pane: u64,
    tab: Option<u64>,
    base: String,
    cursor: String,
    folder: (u64, u64),
    selection_edit: u64,
}

#[derive(Default)]
pub(super) struct Targets([VecDeque<Origin>; 2]);

impl Targets {
    pub(super) fn clear(&mut self, side: usize) {
        self.0[side].clear();
    }

    pub(super) fn failed(&mut self, side: usize, kind: &str, request: u64) {
        self.0[side].retain(|origin| origin.kind != kind || origin.request != request);
    }
}

pub(crate) struct CreationFolder {
    pub(crate) path: String,
    pub(crate) expected: Option<(u64, u64)>,
}

impl Shell {
    pub(crate) fn creation_destination_fields(expected: Option<(u64, u64)>) -> String {
        expected.map_or_else(String::new, |(dev, ino)| {
            format!(r#","destDev":{dev},"destIno":{ino}"#)
        })
    }

    /// A background menu owns its captured folder. A focused action follows the same cursor rule as Paste.
    pub(crate) fn creation_folder(
        &mut self,
        side: usize,
        chosen: Option<&Chosen>,
        cx: &mut Context<Self>,
    ) -> Option<CreationFolder> {
        if let Some(chosen) = chosen {
            return Some(CreationFolder {
                path: chosen.captured.path.to_owned(),
                expected: None,
            });
        }
        match self.focused_creation_destination(side) {
            Ok(path) => Some(path),
            Err(key) => {
                let text = self.locale.catalog.tr(key);
                self.fileops_say(side, &text, false, cx);
                None
            }
        }
    }

    pub(crate) fn focused_creation_folder(&self, side: usize) -> Result<String, &'static str> {
        self.focused_creation_destination(side)
            .map(|folder| folder.path)
    }

    fn focused_creation_destination(&self, side: usize) -> Result<CreationFolder, &'static str> {
        let host = self.panes[side]
            .as_ref()
            .ok_or("menu.refusal.unavailable")?;
        if !self.outlined(side) {
            return Ok(CreationFolder {
                path: host.path.to_owned(),
                expected: None,
            });
        }
        if host.pane.busy()
            || (host.pane.held.total > 0 && host.pane.cursor >= host.pane.held.total)
        {
            return Err("pane.busy");
        }
        let folder = self.cursor_paste_folder(side).ok_or("pane.busy")?;
        let writable = match folder.opened {
            Some(opened) if opened.identity.is_none() => return Err("pane.busy"),
            Some(opened) => opened.writable,
            None => host
                .backend
                .as_ref()
                .is_none_or(|backend| backend.dir_writable(&folder.path)),
        };
        if writable {
            Ok(CreationFolder {
                path: folder.path,
                expected: folder.opened.and_then(|open| open.identity),
            })
        } else {
            Err("palette.reason.read_only")
        }
    }

    // A watch can renumber the outline during creation. Compare the pane, directory and cursor by identity.
    fn creation_in_outline(&self, side: usize, parent: &str) -> Option<OutlineOrigin> {
        let host = self.panes[side].as_ref()?;
        if !self.outlined(side) || host.pane.place() != host.path {
            return None;
        }
        let name = parent
            .strip_prefix(host.path.trim_end_matches('/'))?
            .strip_prefix('/')?;
        let folder = host
            .pane
            .open_folders
            .iter()
            .find(|open| open.name == name)?;
        let row = host.pane.held.row(host.pane.cursor)?;
        Some(OutlineOrigin {
            pane: host.pane.identity(),
            tab: self.active_tab_identity(side),
            base: host.path.to_owned(),
            cursor: row.name.to_owned(),
            folder: folder.identity?,
            selection_edit: host.input.selection.user_edit(),
        })
    }

    pub(super) fn fileops_new_folder(
        &mut self,
        side: usize,
        chosen: Option<&Chosen>,
        cx: &mut Context<Self>,
    ) {
        // Focus.js:271: Recent holds no folder, so the refusal lands before any mkdir.
        if self.recent_refuses(side, "places.recent.new_folder_refused", cx) {
            return;
        }
        let Some(folder) = self.creation_folder(side, chosen, cx) else {
            return;
        };
        let base = self.locale.catalog.tr("prompt.newFolder");
        let expected = Self::creation_destination_fields(folder.expected);
        let line = format!(
            r#"{{"c":"mkdir","path":"{}","defaultBase":"{}"{expected}}}"#,
            escape(&folder.path),
            escape(&base)
        );
        self.fileops_send(side, line, cx);
    }

    // Sample inputs: {"c":"duplicate","path":"/a/f"}, {"c":"mkdir","path":"/b"}.
    pub(super) fn fileops_creation_request(
        &mut self,
        side: usize,
        line: String,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let command = flea::json::field_str(&line, "c").unwrap_or_default();
        let Some(path) = flea::json::field_str(&line, "path") else {
            return Some(line);
        };
        let (kind, parent) = match command.as_str() {
            "duplicate" => ("duplicated", crate::navigation::history::parent_of(&path)),
            "mkdir" => ("made", path.as_str()),
            _ => return Some(line),
        };
        let prefix = line.trim_end().strip_suffix('}')?;
        let request = self.fileops_creation_requested(side, kind, parent, cx)?;
        // Preserve all independent fields, including an optional localized mkdir defaultBase.
        Some(format!("{prefix},\"request\":{request}}}"))
    }

    pub(crate) fn fileops_creation_requested(
        &mut self,
        side: usize,
        kind: &'static str,
        parent: &str,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let host = self.panes[side].as_ref()?;
        self.menu.sequence += 1;
        let request = self.menu.sequence;
        let background = kind != "duplicated";
        let origin = Origin {
            request,
            kind,
            parent: parent.to_owned(),
            identity: identity(host, side, background),
            background,
            outline: background
                .then(|| self.creation_in_outline(side, parent))
                .flatten(),
        };
        let pending = &mut self.operations.fileops.creations.0[side];
        // New File has one modal owner; a canceled card cannot leave an unbounded receipt queue.
        if kind == "newFile" {
            pending.retain(|origin| origin.kind != kind);
        }
        if pending.len() >= MAX_PENDING_CREATIONS {
            let text = self.locale.catalog.tr("pane.busy");
            self.fileops_say(side, &text, false, cx);
            return None;
        }
        pending.push_back(origin);
        Some(request)
    }

    pub(super) fn fileops_created_target(
        &mut self,
        side: usize,
        kind: &str,
        request: Option<u64>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let parent = crate::navigation::history::parent_of(&path).to_owned();
        let pending = &mut self.operations.fileops.creations.0[side];
        let origin = pending
            .iter()
            .position(|origin| {
                origin.kind == kind
                    && request.map_or(origin.parent == parent, |id| origin.request == id)
            })
            .and_then(|at| pending.remove(at));
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        if (request.is_some() && origin.is_none())
            || origin
                .as_ref()
                .is_some_and(|origin| origin.parent != parent)
            || origin.as_ref().is_some_and(|origin| match &origin.outline {
                Some(outline) => self.creation_in_outline(side, &parent).as_ref() != Some(outline),
                None => origin.identity != identity(host, side, origin.background),
            })
            || (host.path != parent && origin.is_none())
        {
            return false;
        }
        if let Some(outline) = origin.and_then(|origin| origin.outline) {
            let target = CreationTarget {
                path,
                expected_parent: outline.folder,
                rename: kind == "made",
            };
            return self.step(side, Step::RefreshCreated(target), window, cx) == Ok(true);
        }
        if host.path == parent {
            let arrived = (kind == "made")
                .then(|| self.operations.fileops.arrival[side].replace(path.clone()));
            let landed = self.step(side, Step::Refresh(Some(path)), window, cx) == Ok(true);
            if !landed && let Some(previous) = arrived {
                self.operations.fileops.arrival[side] = previous;
            }
            return landed;
        }
        let arrived =
            (kind == "made").then(|| self.operations.fileops.arrival[side].replace(path.clone()));
        let previous = self.panes[side]
            .as_mut()
            .and_then(|host| host.nav.pending_select.replace(path));
        match self.step(side, Step::OpenPlace(parent), window, cx) {
            Ok(true) => true,
            _ => {
                if let Some(host) = self.panes[side].as_mut() {
                    host.nav.pending_select = previous;
                }
                if let Some(previous) = arrived {
                    self.operations.fileops.arrival[side] = previous;
                }
                false
            }
        }
    }
}
