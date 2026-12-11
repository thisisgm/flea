//! Bounded paginated agent.query across mounted surfaces without statting off-viewport files.
use super::redact::sanitize_text;
use crate::{
    state::Shell,
    visual::{number, object},
    window::{pane::PaneHost, startup::View},
};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use gpui::App;

pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Params {
    pub surface: Option<String>,
    pub text: Option<String>,
    pub from: usize,
    pub limit: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            surface: None,
            text: None,
            from: 0,
            limit: DEFAULT_LIMIT,
        }
    }
}

impl Params {
    // Sample input: {"surface":"pane.0","text":"report","from":0,"limit":20}
    pub fn parse(params: Option<&Json>) -> Result<Self, rpc::Error> {
        let mut parsed = Self::default();
        let Some(params) = params else {
            return Ok(parsed);
        };
        let Json::Obj(fields) = params else {
            return Err(rpc::Error::new(
                rpc::INVALID_PARAMS,
                "agent.query params must be an object",
            ));
        };
        for (key, value) in fields {
            match key.as_str() {
                "surface" | "within" => {
                    let Some(text) = value.as_str().filter(|s| !s.is_empty()) else {
                        return Err(rpc::Error::new(
                            rpc::INVALID_PARAMS,
                            "surface must be a non-empty string",
                        ));
                    };
                    parsed.surface = Some(text.to_owned());
                }
                "text" => {
                    let Some(text) = value.as_str() else {
                        return Err(rpc::Error::new(
                            rpc::INVALID_PARAMS,
                            "text must be a string",
                        ));
                    };
                    parsed.text = Some(sanitize_text(text));
                }
                "from" => {
                    let raw = super::diff::parse_u64(value).ok_or_else(|| {
                        rpc::Error::new(rpc::INVALID_PARAMS, "from must be a non-negative integer")
                    })?;
                    parsed.from = raw as usize;
                }
                "limit" => {
                    let raw = super::diff::parse_u64(value).ok_or_else(|| {
                        rpc::Error::new(rpc::INVALID_PARAMS, "limit must be a positive integer")
                    })?;
                    if raw == 0 {
                        return Err(rpc::Error::new(
                            rpc::INVALID_PARAMS,
                            "limit must be at least 1",
                        ));
                    }
                    parsed.limit = (raw as usize).min(MAX_LIMIT);
                }
                _ => {
                    return Err(rpc::Error::new(
                        rpc::INVALID_PARAMS,
                        format!("Unknown parameter for agent.query: {key}"),
                    ));
                }
            }
        }
        Ok(parsed)
    }
}

/// Case-insensitive multi-word substring matcher: every whitespace token must appear in `haystack`.
pub fn matches_query(haystack: &str, needle: Option<&str>) -> bool {
    let Some(needle) = needle.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let lower = haystack.to_lowercase();
    needle
        .split_whitespace()
        .all(|word| lower.contains(&word.to_lowercase()))
}

pub fn paginate(revision: u64, all: Vec<Json>, from: usize, limit: usize) -> Json {
    let total = all.len();
    let clamped_limit = limit.clamp(1, MAX_LIMIT);
    let start = from.min(total);
    let end = start.saturating_add(clamped_limit).min(total);
    let items: Vec<Json> = all.into_iter().skip(start).take(end - start).collect();
    let more = total.saturating_sub(start + items.len());
    object([
        ("revision", number(revision)),
        ("total", number(total)),
        ("from", number(start)),
        ("limit", number(clamped_limit)),
        ("more", number(more)),
        ("items", Json::Arr(items)),
        ("untrusted_content", Json::Bool(true)),
    ])
}

pub fn execute(shell: &Shell, cx: &App, params: &Params) -> Json {
    let want = params.surface.as_deref();
    let needle = params.text.as_deref();
    let mut matches = Vec::new();
    let include = |id: &str| want.is_none_or(|target| target == id);

    if include("pane.0") {
        if let Some(host) = shell.panes[0].as_ref() {
            collect_pane_matches("pane.0", host, needle, &mut matches);
        }
    }
    if include("pane.1") && shell.view == View::Dual {
        if let Some(host) = shell.panes[1].as_ref() {
            collect_pane_matches("pane.1", host, needle, &mut matches);
        }
    }
    if include("tabs") {
        collect_tab_matches(shell, needle, &mut matches);
    }
    if include("rail") {
        collect_rail_matches(shell, cx, needle, &mut matches);
    }
    if include("settings") && shell.settings.opened {
        collect_settings_matches(shell, cx, needle, &mut matches);
    }

    paginate(shell.agent.revision, matches, params.from, params.limit)
}

fn collect_pane_matches(surface: &str, host: &PaneHost, needle: Option<&str>, out: &mut Vec<Json>) {
    let held = &host.pane.held;
    for (offset, row) in held.rows.iter().enumerate() {
        let name = sanitize_text(&row.name);
        if !matches_query(&name, needle) {
            continue;
        }
        let idx = held.index_at(offset);
        out.push(object([
            ("surface", Json::Str(surface.into())),
            ("kind", Json::Str("row".into())),
            ("idx", number(idx)),
            ("name", Json::Str(name)),
            ("dir", Json::Bool(row.dir)),
            ("size", number(row.size)),
        ]));
    }
}

fn collect_tab_matches(shell: &Shell, needle: Option<&str>, out: &mut Vec<Json>) {
    let side = shell.focus_side;
    let state = &shell.strip.tabs[side];
    let path = shell.panes[side]
        .as_ref()
        .map_or("", |host| host.path.as_str());
    let home_label = shell.locale.catalog.tr("tabs.home");
    for (index, raw_label) in state
        .labels(path, &shell.strip.home, &home_label)
        .into_iter()
        .enumerate()
    {
        let label = sanitize_text(&raw_label);
        let tab_path = sanitize_text(&state.path_at(index, path));
        let combined = format!("{label} {tab_path}");
        if !matches_query(&combined, needle) {
            continue;
        }
        out.push(object([
            ("surface", Json::Str("tabs".into())),
            ("kind", Json::Str("tab".into())),
            ("index", number(index)),
            ("label", Json::Str(label)),
            ("path", Json::Str(tab_path)),
        ]));
    }
}

fn collect_rail_matches(shell: &Shell, cx: &App, needle: Option<&str>, out: &mut Vec<Json>) {
    let Some(join) = shell.rail.as_ref() else {
        return;
    };
    let producer = join.places.read(cx);
    let mut index = 0usize;
    for section in &producer.sections {
        for entry in &section.rows {
            let raw_label = if !entry.label.is_empty() {
                entry.label.clone()
            } else if !entry.label_key.is_empty() {
                shell.locale.catalog.tr(entry.label_key)
            } else {
                String::new()
            };
            let label = sanitize_text(&raw_label);
            let target = if !entry.path.is_empty() {
                sanitize_text(&entry.path)
            } else {
                sanitize_text(&entry.uri)
            };
            let combined = format!("{label} {target}");
            if matches_query(&combined, needle) {
                out.push(object([
                    ("surface", Json::Str("rail".into())),
                    ("kind", Json::Str("place".into())),
                    ("index", number(index)),
                    ("label", Json::Str(label)),
                    ("path_or_uri", Json::Str(target)),
                ]));
            }
            index += 1;
        }
    }
}

fn collect_settings_matches(shell: &Shell, cx: &App, needle: Option<&str>, out: &mut Vec<Json>) {
    let Some(panel_entity) = shell.settings.panel.as_ref() else {
        return;
    };
    let panel = &panel_entity.read(cx).panel;
    for (index, row) in panel.rows.iter().enumerate() {
        let label = sanitize_text(&row.label.resolve(&panel.catalog));
        let value = sanitize_text(&row.value.resolve(&panel.catalog));
        let id = sanitize_text(&row.id);
        let combined = format!("{id} {label} {value}");
        if !matches_query(&combined, needle) {
            continue;
        }
        out.push(object([
            ("surface", Json::Str("settings".into())),
            ("kind", Json::Str("setting".into())),
            ("index", number(index)),
            ("id", Json::Str(id)),
            ("label", Json::Str(label)),
            ("value", Json::Str(value)),
        ]));
    }
}
