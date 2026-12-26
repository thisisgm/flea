//! Tag rail activation enters the existing search flow without a second query engine.
use super::*;
use crate::window::startup::View;

impl Shell {
    pub(crate) fn search_tag(
        &mut self,
        side: usize,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get(side).and_then(Option::as_ref) else {
            return;
        };
        if self.input_blocked(cx)
            || (side == 1 && self.view != View::Dual)
            || host.stopped
            || host.backend.is_none()
            || self.locked_folder(side).is_some()
            || !host.search.owner.session.takes_query()
        {
            return;
        }
        let mut below = None;
        if !host.search.owner.active() {
            below = self.swap_tagged(side);
            let host = self.panes[side].as_mut().expect("checked pane");
            host.search
                .left_from(self.view, &host.path, host.pane.scroll_y);
        }
        self.focus_pane(side, cx);
        self.rail_focus(false, cx);
        if let Some(host) = self.panes[side].as_mut()
            && host.jump.owner.up()
        {
            host.jump.close();
        }
        self.filter_update(
            side,
            |filter, pane| {
                filter.close(pane);
                None
            },
            cx,
        );
        let query = format!("tag:{name}");
        self.search_update(
            side,
            None,
            |search, host| {
                search.open_query(&query, host);
                if let Some(folder) = below.filter(|folder| *folder != search.session.from) {
                    search.session.from = folder;
                    search.session.pending_select.clear();
                }
            },
            window,
            cx,
        );
        // A tag lists no folder, so a Recent chosen before it ends here instead.
        self.cancel_recent_ask(side, cx);
        window.focus(&self.focus, cx);
    }
}

#[cfg(test)]
#[path = "search_tag_wire_tests.rs"]
mod wire_tests;

pub(super) fn resolve_line(
    line: String,
    settings: &flea::jsondoc::Json,
    catalog: &flea::i18n::I18n,
) -> String {
    if !needs_tag_resolution(&line) {
        return line;
    }
    let custom = flea::ui_logic_rail_places::tagnames::custom_names(settings);
    resolve_query_line(line, &custom, catalog)
}

pub(super) fn needs_tag_resolution(line: &str) -> bool {
    line.contains(r#""c":"searchquery""#)
        && line
            .as_bytes()
            .windows(4)
            .any(|window| window.eq_ignore_ascii_case(b"tag:"))
}

pub(crate) fn resolve_query_line(
    line: String,
    custom: &flea::ui_logic_rail_places::tagnames::CustomNames,
    catalog: &flea::i18n::I18n,
) -> String {
    use flea::jsondoc::{self, Json};
    if !needs_tag_resolution(&line) {
        return line;
    }
    let Ok(Json::Obj(mut pairs)) = jsondoc::parse(&line) else {
        return line;
    };
    if !pairs
        .iter()
        .any(|(k, v)| k == "c" && v.as_str() == Some("searchquery"))
    {
        return line;
    }
    let mut changed = false;
    for (k, v) in &mut pairs {
        if k == "query"
            && let Some(raw) = v.as_str()
        {
            let resolved =
                flea::ui_logic_rail_places::tagnames::resolve_search_query(raw, custom, catalog);
            if resolved != raw {
                *v = Json::Str(resolved);
                changed = true;
            }
        }
    }
    if changed {
        jsondoc::render_compact(&Json::Obj(pairs))
    } else {
        line
    }
}
