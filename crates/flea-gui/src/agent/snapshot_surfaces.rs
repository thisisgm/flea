//! Mounted browse/preview surface collectors; closed surfaces stay unmounted (Rule 6).
use super::{
    capabilities,
    redact::{sanitize_excerpt, sanitize_text},
    snapshot::{MAX_EXCERPT_CHARS, MAX_ROW_LIMIT},
    SurfaceState,
};
use crate::{
    g2::quick_look_overlay::{doc::View as QuickLookDocView, Body as QuickLookBody},
    state::Shell,
    visual::{number, object},
    window::{selection_preview::Mounted, startup::View},
};
use flea::{jsondoc::Json, ui_logic_file_search::Kind as SearchKind};
use gpui::App;

pub(super) fn preview_column_open(shell: &Shell, cx: &App) -> bool {
    shell.view == View::Columns
        && shell.panes[shell.focus_side]
            .as_ref()
            .and_then(|host| host.preview.as_ref())
            .is_some_and(|preview| preview.read(cx).visible)
}

pub(super) fn collect_tabs(shell: &Shell) -> SurfaceState {
    let side = shell.focus_side;
    let state = &shell.strip.tabs[side];
    let path = shell.panes[side]
        .as_ref()
        .map_or("", |host| host.path.as_str());
    let home_label = shell.locale.catalog.tr("tabs.home");
    let labels = state.labels(path, &shell.strip.home, &home_label);
    let tabs: Vec<Json> = labels
        .into_iter()
        .enumerate()
        .map(|(index, label)| {
            object([
                ("index", number(index)),
                ("label", Json::Str(sanitize_text(&label))),
                (
                    "path",
                    Json::Str(sanitize_text(&state.path_at(index, path))),
                ),
            ])
        })
        .collect();
    SurfaceState {
        id: "tabs",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("visible", Json::Bool(shell.tab_strip_visible())),
            ("active_index", number(state.current())),
            ("count", number(state.count())),
            ("tabs", Json::Arr(tabs)),
        ]),
        actions: capabilities::TABS_ACTIONS,
    }
}

pub(super) fn collect_rail(shell: &Shell, cx: &App) -> SurfaceState {
    let Some(join) = shell.rail.as_ref() else {
        return SurfaceState::closed("rail", capabilities::RAIL_ACTIONS);
    };
    let visible = join.host.read(cx).rail.shown();
    let producer = join.places.read(cx);
    let active_path = shell.panes[shell.focus_side]
        .as_ref()
        .map_or("", |host| host.path.as_str());
    let mut items = Vec::new();
    let mut index = 0usize;
    for section in &producer.sections {
        for entry in &section.rows {
            if items.len() >= MAX_ROW_LIMIT {
                break;
            }
            let label = if !entry.label.is_empty() {
                entry.label.clone()
            } else if !entry.label_key.is_empty() {
                shell.locale.catalog.tr(entry.label_key)
            } else {
                String::new()
            };
            let target = if !entry.path.is_empty() {
                entry.path.as_str()
            } else {
                entry.uri.as_str()
            };
            items.push(object([
                ("index", number(index)),
                (
                    "group",
                    Json::Str(crate::ipc::rail::group_name(entry.group).into()),
                ),
                (
                    "kind",
                    Json::Str(crate::ipc::rail::kind_name(entry.kind).into()),
                ),
                ("label", Json::Str(sanitize_text(&label))),
                ("path_or_uri", Json::Str(sanitize_text(target))),
                ("mounted", entry.mounted.map_or(Json::Null, Json::Bool)),
                (
                    "active",
                    Json::Bool(!target.is_empty() && target == active_path),
                ),
            ]));
            index += 1;
        }
    }
    SurfaceState {
        id: "rail",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("visible", Json::Bool(visible)),
            ("count", number(items.len())),
            ("items", Json::Arr(items)),
        ]),
        actions: capabilities::RAIL_ACTIONS,
    }
}

pub(super) fn collect_search(shell: &Shell) -> SurfaceState {
    let Some(host) = shell.panes[shell.focus_side].as_ref() else {
        return SurfaceState::closed("search", capabilities::SEARCH_ACTIONS);
    };
    if !host.search.owner.active() {
        return SurfaceState::closed("search", capabilities::SEARCH_ACTIONS);
    }
    let session = &host.search.owner.session;
    let mode = match session.kind {
        SearchKind::Contents => "contents",
        SearchKind::Names => "name",
    };
    SurfaceState {
        id: "search",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: object([
            ("mode", Json::Str(mode.into())),
            ("query", Json::Str(sanitize_text(&session.query))),
            ("running", Json::Bool(session.running)),
            ("result_count", number(session.total)),
            ("scanned", number(session.scanned)),
            ("base", Json::Str(sanitize_text(&session.base))),
        ]),
        actions: capabilities::SEARCH_ACTIONS,
    }
}

pub(super) fn collect_quick_look(shell: &Shell, cx: &App) -> SurfaceState {
    let Some(host) = shell.quick_look.as_ref() else {
        return SurfaceState::closed("quick_look", capabilities::QUICK_LOOK_ACTIONS);
    };
    let view = host.view.read(cx);
    if !view.is_open() {
        return SurfaceState::closed("quick_look", capabilities::QUICK_LOOK_ACTIONS);
    }
    let mut fields = vec![
        ("revealed".into(), Json::Bool(view.is_revealed())),
        ("expanded".into(), Json::Bool(view.is_expanded())),
    ];
    if let Some(subject) = view.subject() {
        fields.push(("name".into(), Json::Str(sanitize_text(&subject.name))));
        match &subject.body {
            QuickLookBody::Pending => fields.push(("kind".into(), Json::Str("loading".into()))),
            QuickLookBody::Text { lines, count } => {
                fields.push(("kind".into(), Json::Str("text".into())));
                fields.push(("count".into(), Json::Str(sanitize_text(count))));
                let joined = lines.join("\n");
                fields.push((
                    "text_excerpt".into(),
                    Json::Str(sanitize_excerpt(&joined, MAX_EXCERPT_CHARS)),
                ));
            }
            QuickLookBody::Doc(doc) => {
                fields.push(("kind".into(), Json::Str(doc.kind().into())));
                fields.push(("path".into(), Json::Str(sanitize_text(&doc.path))));
                if let QuickLookDocView::Media(media) = &doc.view {
                    let player = media.player.read(cx);
                    fields.push(("media_position_ms".into(), number(player.position)));
                }
            }
            QuickLookBody::CannotShow {
                sentence, error, ..
            } => {
                fields.push(("kind".into(), Json::Str("cannot_show".into())));
                fields.push(("message".into(), Json::Str(sanitize_text(sentence))));
                fields.push(("error".into(), Json::Bool(*error)));
            }
            QuickLookBody::Diff { title, .. } | QuickLookBody::Refused { title, .. } => {
                fields.push(("kind".into(), Json::Str("compare".into())));
                fields.push(("title".into(), Json::Str(sanitize_text(title))));
            }
            QuickLookBody::Image { .. }
            | QuickLookBody::Link { .. }
            | QuickLookBody::Raw { .. } => {
                fields.push(("kind".into(), Json::Str("image".into())));
            }
        }
    }
    SurfaceState {
        id: "quick_look",
        open: true,
        modal: true,
        agent_forbidden: false,
        fields: Json::Obj(fields),
        actions: capabilities::QUICK_LOOK_ACTIONS,
    }
}

pub(super) fn collect_preview_column(shell: &Shell, cx: &App) -> SurfaceState {
    if !preview_column_open(shell, cx) {
        return SurfaceState::closed("preview_column", capabilities::PREVIEW_COLUMN_ACTIONS);
    }
    let Some(preview) = shell.panes[shell.focus_side]
        .as_ref()
        .and_then(|host| host.preview.as_ref())
    else {
        return SurfaceState::closed("preview_column", capabilities::PREVIEW_COLUMN_ACTIONS);
    };
    let view = preview.read(cx);
    let loading = view.loading();
    let mut fields = vec![
        ("visible".into(), Json::Bool(view.visible)),
        ("ready".into(), Json::Bool(!loading && view.drawn.is_some())),
    ];
    if let Some(frame) = view.drawn.as_ref() {
        let path =
            crate::navigation::history::join(&frame.subject.directory, &frame.subject.row.name);
        fields.push(("path".into(), Json::Str(sanitize_text(&path))));
        fields.push(("kind".into(), Json::Str(frame.kind.name().into())));
        if let Mounted::Media(Some(player)) = &frame.mounted {
            fields.push(("media_position_ms".into(), number(player.read(cx).position)));
        }
    }
    SurfaceState {
        id: "preview_column",
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: Json::Obj(fields),
        actions: capabilities::PREVIEW_COLUMN_ACTIONS,
    }
}
