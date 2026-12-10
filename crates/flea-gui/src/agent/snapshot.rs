//! Bounded Tier 0 read-only surface snapshot collector (strict Rule 1 and Rule 6).
use super::{
    capabilities,
    diff::{SnapshotMeta, StoredSnapshot},
    redact::redact_json_secrets,
    snapshot_overlays as overlays, snapshot_pane as pane, snapshot_surfaces as surfaces,
    wait::WaitState,
    SurfaceState,
};
use crate::{
    state::Shell,
    visual::{number, object, view_name},
    window::startup::View,
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use gpui::{App, Window};

pub const DEFAULT_ROW_LIMIT: usize = 50;
pub const MAX_ROW_LIMIT: usize = 100;
pub const MAX_EXCERPT_CHARS: usize = 1_500;

#[derive(Clone, Debug)]
pub struct Options {
    pub surfaces: Option<Vec<String>>,
    pub include_closed: bool,
    pub row_limit: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            surfaces: None,
            include_closed: true,
            row_limit: DEFAULT_ROW_LIMIT,
        }
    }
}

impl Options {
    // Sample input: {"surfaces":["window","pane.0"],"include_closed":true,"row_limit":50}
    pub fn parse(params: Option<&Json>) -> Result<Self, rpc::Error> {
        let mut options = Self::default();
        let Some(params) = params else {
            return Ok(options);
        };
        let Json::Obj(fields) = params else {
            return Err(rpc::Error::new(
                rpc::INVALID_PARAMS,
                "agent.snapshot params must be an object",
            ));
        };
        for (key, value) in fields {
            match key.as_str() {
                "surfaces" => options.surfaces = Some(parse_string_list(value)?),
                "include_closed" => {
                    options.include_closed = value.as_bool().ok_or_else(|| {
                        rpc::Error::new(rpc::INVALID_PARAMS, "include_closed must be a boolean")
                    })?;
                }
                "row_limit" => options.row_limit = parse_row_limit(value)?,
                _ => {
                    return Err(rpc::Error::new(
                        rpc::INVALID_PARAMS,
                        "Unknown parameter for agent.snapshot",
                    ));
                }
            }
        }
        Ok(options)
    }
}

// Sample input: Json::Arr([Json::Str("window"), Json::Str("pane.0")])
pub(crate) fn parse_string_list(value: &Json) -> Result<Vec<String>, rpc::Error> {
    let Json::Arr(items) = value else {
        return Err(rpc::Error::new(
            rpc::INVALID_PARAMS,
            "surfaces must be an array of strings",
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(rpc::Error::new(
                rpc::INVALID_PARAMS,
                "surfaces entries must be strings",
            ));
        };
        out.push(text.to_owned());
    }
    Ok(out)
}

// Sample input: Json::Num("50") -> Ok(50); Json::Num("500") -> Ok(100).
pub(crate) fn parse_row_limit(value: &Json) -> Result<usize, rpc::Error> {
    let raw = super::diff::parse_u64(value)
        .ok_or_else(|| rpc::Error::new(rpc::INVALID_PARAMS, "row_limit must be an integer"))?;
    Ok((raw as usize).min(MAX_ROW_LIMIT))
}

pub struct Collected {
    pub meta: SnapshotMeta,
    pub stored: StoredSnapshot,
    pub json: Json,
}

pub fn collect(shell: &Shell, window: &Window, cx: &App, options: &Options) -> Collected {
    let all = collect_all(shell, window, cx, options.row_limit);
    let mut open_entries = Vec::new();
    let mut closed_names = Vec::new();
    let mut modal_blocking = false;
    for surface in all {
        if surface.open {
            modal_blocking |= surface.modal;
            let json = surface_to_json(&surface);
            open_entries.push((surface.id.to_owned(), json));
        } else {
            closed_names.push(surface.id.to_owned());
        }
    }
    let meta = snapshot_meta(shell, window);
    let stored =
        StoredSnapshot::from_parts(meta.revision, open_entries.clone(), closed_names.clone());
    let filtered_surfaces: Vec<Json> = open_entries
        .into_iter()
        .filter(|(id, _)| {
            options
                .surfaces
                .as_ref()
                .is_none_or(|want| want.iter().any(|name| name == id))
        })
        .map(|(_, value)| value)
        .collect();
    let closed_json: Vec<Json> = if options.include_closed {
        closed_names
            .iter()
            .filter(|id| {
                options
                    .surfaces
                    .as_ref()
                    .is_none_or(|want| want.iter().any(|name| name == *id))
            })
            .map(|id| object([("id", Json::Str(id.clone())), ("open", Json::Bool(false))]))
            .collect()
    } else {
        Vec::new()
    };
    let json = object([
        ("revision", number(meta.revision)),
        ("listing_id", number(meta.listing_id)),
        ("presented_frame", number(meta.presented_frame)),
        ("idle", Json::Bool(meta.idle)),
        ("modal_blocking", Json::Bool(modal_blocking)),
        ("surfaces", Json::Arr(filtered_surfaces)),
        ("closed_surfaces", Json::Arr(closed_json)),
        ("untrusted_content", Json::Bool(true)),
    ]);
    Collected { meta, stored, json }
}

pub fn snapshot_meta(shell: &Shell, window: &Window) -> SnapshotMeta {
    let listing_id = shell.panes[shell.focus_side]
        .as_ref()
        .map_or(0, |host| host.pane.held.listing);
    let presented_frame = shell
        .presented_frames(window)
        .map_or(0, |frames| frames.presented);
    SnapshotMeta {
        revision: shell.agent.revision,
        listing_id,
        presented_frame,
        idle: shell.pending_requests() == 0,
    }
}

pub fn wait_state(shell: &Shell, window: &Window, cx: &App) -> WaitState {
    let focused = shell.panes[shell.focus_side].as_ref();
    let meta = snapshot_meta(shell, window);
    WaitState {
        revision: meta.revision,
        listing_id: meta.listing_id,
        presented_frame: meta.presented_frame,
        pending_requests: shell.pending_requests(),
        listing_busy: focused.is_some_and(|host| host.pane.busy()),
        path: focused.map_or_else(String::new, |host| host.path.clone()),
        open_surfaces: open_surface_ids(shell, cx),
    }
}

pub fn open_surface_ids(shell: &Shell, cx: &App) -> Vec<&'static str> {
    let mut ids = vec!["window"];
    if shell.panes[0].is_some() {
        ids.push("pane.0");
    }
    if shell.view == View::Dual && shell.panes[1].is_some() {
        ids.push("pane.1");
    }
    ids.push("tabs");
    ids.push("rail");
    if shell.panes[shell.focus_side]
        .as_ref()
        .is_some_and(|host| host.search.owner.active())
    {
        ids.push("search");
    }
    if shell.quick_look_open(cx) {
        ids.push("quick_look");
    }
    if surfaces::preview_column_open(shell, cx) {
        ids.push("preview_column");
    }
    if shell.settings.opened {
        ids.push("settings");
    }
    ids.push("status");
    if shell.rename.edit.is_some() || shell.rename.bulk.is_some() {
        ids.push("rename");
    }
    if shell.properties.is_some() {
        ids.push("properties");
    }
    if overlays::trash_open(shell, cx) {
        ids.push("trash");
    }
    if shell.unlock_holds_keyboard(cx) {
        ids.push("unlock");
    }
    if overlays::share_open(shell, cx) {
        ids.push("share");
    }
    if overlays::dialogs_open(shell, cx) {
        ids.push("dialogs");
    }
    ids
}

fn surface_to_json(surface: &SurfaceState) -> Json {
    let safe_fields = redact_json_secrets(surface.fields.clone());
    let enabled_actions: Vec<Json> = surface
        .actions
        .iter()
        .filter(|action| action.tier == super::Tier::Read)
        .map(|action| Json::Str(action.name.into()))
        .collect();
    let mut fields = vec![
        ("id".into(), Json::Str(surface.id.into())),
        ("open".into(), Json::Bool(surface.open)),
        ("fields".into(), safe_fields),
        ("actions".into(), Json::Arr(enabled_actions)),
    ];
    if surface.modal {
        fields.push(("modal".into(), Json::Bool(true)));
    }
    if surface.agent_forbidden {
        fields.push(("agent_forbidden".into(), Json::Bool(true)));
    }
    Json::Obj(fields)
}

fn collect_all(shell: &Shell, window: &Window, cx: &App, row_limit: usize) -> Vec<SurfaceState> {
    vec![
        collect_window(shell, window, cx),
        pane::collect_pane(shell, 0, row_limit),
        pane::collect_pane(shell, 1, row_limit),
        surfaces::collect_tabs(shell),
        surfaces::collect_rail(shell, cx),
        surfaces::collect_search(shell),
        surfaces::collect_quick_look(shell, cx),
        surfaces::collect_preview_column(shell, cx),
        overlays::collect_settings(shell, cx),
        overlays::collect_status(shell, cx),
        overlays::collect_rename(shell),
        overlays::collect_properties(shell),
        overlays::collect_trash(shell, cx),
        overlays::collect_unlock(shell, cx),
        overlays::collect_share(shell, cx),
        overlays::collect_dialogs(shell, cx),
    ]
}

fn collect_window(shell: &Shell, window: &Window, cx: &App) -> SurfaceState {
    let size = window.viewport_size();
    let frame = shell
        .presented_frames(window)
        .map_or(0, |frames| frames.presented);
    let pending = shell.pending_requests();
    let focus_surface = shell.focus_view(window, cx);
    let modal_blocking = shell.input_blocked(cx);
    SurfaceState {
        id: "window",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("pid", number(std::process::id())),
            ("revision", number(shell.agent.revision)),
            ("presented_frame", number(frame)),
            ("view", Json::Str(view_name(shell.view).into())),
            ("focus_side", number(shell.focus_side)),
            ("focus_surface", Json::Str(focus_surface.into())),
            (
                "window_size",
                object([
                    ("width", number(f32::from(size.width).round() as i64)),
                    ("height", number(f32::from(size.height).round() as i64)),
                ]),
            ),
            ("busy", Json::Bool(pending > 0)),
            ("pending_requests", number(pending)),
            ("modal_blocking", Json::Bool(modal_blocking)),
        ]),
        actions: capabilities::WINDOW_ACTIONS,
    }
}
