//! The accessible grid uses the same tile range as the frame painter.
use super::{paint::bounds_of, DropKind, GridElement, GridState};
use crate::{
    accessibility::{
        listing::{row_node, set_emblem_description, ListingRow},
        set_active_descendant, PaneOwner, Viewport,
    },
    state::Shell,
    window::startup::View,
};
use flea::i18n::I18n;
use gpui::{A11ySubtreeBuilder, Bounds, Context, Pixels, Window};
use std::{rc::Rc, sync::Arc};

impl GridState {
    /// Takes a new catalog's drop labels and emblem words; a change drops shaped drop labels once.
    pub fn set_catalog(&mut self, catalog: &Arc<I18n>) {
        let identity = Arc::downgrade(catalog);
        if self.catalog.strong_count() > 0 && self.catalog.ptr_eq(&identity) {
            return;
        }
        self.catalog = identity;
        self.words = crate::row::format::Words::from_catalog(catalog);
        let labels =
            ["grid.drop.move", "grid.drop.copy", "grid.drop.link"].map(|key| catalog.tr(key));
        if labels != self.labels {
            self.labels = labels;
            self.shaped_labels = None;
        }
    }

    pub fn label(&self, kind: DropKind) -> &str {
        &self.labels[kind as usize]
    }
}

impl GridElement {
    pub(crate) fn with_accessibility(mut self, owner: PaneOwner, label: String) -> Self {
        self.owner = Some(owner);
        self.accessible_label = Some(label);
        self
    }

    pub(crate) fn with_a11y_click(
        mut self,
        click: crate::accessibility::listing::ClickRow,
        label: String,
    ) -> Self {
        self.a11y_click = Some(click);
        self.accessible_label = Some(label);
        self
    }

    pub(super) fn accessible_tiles(
        &self,
        bounds: Bounds<Pixels>,
        viewport: &mut Viewport<ListingRow>,
        builder: &mut A11ySubtreeBuilder,
    ) {
        let state = self.state.borrow();
        for tile in &state.drawn {
            let Some(row) = self.held.row(tile.listing) else {
                continue;
            };
            let target = ListingRow::new(self.held.listing, tile.listing, tile.view, row);
            let id = builder.synthetic_node_id((self.held.listing, &row.name));
            let current = tile.cursor && self.focus.focused();
            let mut node = row_node(&row.name, tile.selected, current, !tile.editing);
            set_emblem_description(&mut node, tile.emblems, &state.words);
            let child = viewport.push(
                builder,
                id,
                bounds_of(bounds.origin, tile.cell),
                node,
                (!tile.editing).then_some(target),
            );
            set_active_descendant(builder.parent_node(), child, current);
        }
    }
}

impl Shell {
    pub(super) fn grid_a11y_open(
        &mut self,
        side: usize,
        target: &ListingRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.accessible_viewport_host(side, View::Grid, cx) else {
            return;
        };
        let Some(grid) = host.grid.as_ref().filter(|grid| {
            grid.view.visible && grid.next_view.is_none() && !grid.view.landing_wait
        }) else {
            return;
        };
        let state = grid.state.borrow();
        if !target.matches(host)
            || state
                .frame_held
                .as_ref()
                .is_none_or(|held| !Rc::ptr_eq(held, &host.pane.held))
            || state
                .drawn_row(target.index)
                .is_none_or(|tile| tile.view != target.position || tile.editing)
            || self.renaming_row(side) == Some(target.index)
        {
            return;
        }
        drop(state);
        self.open_accessible_listing_row(side, target.index, window, cx);
    }
}

#[cfg(test)]
#[gpui::test]
fn grid_accessibility_refuses_a_saved_click_after_focus_or_identity_changes(
    cx: &mut gpui::TestAppContext,
) {
    use crate::window::dispatch::test_shell::{land, open_root_with};
    use flea::protocol::RowFacts;

    let (shell, mut cx) = open_root_with(cx, r#""view":"grid","keys":"default""#, None);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![RowFacts {
            name: "child".into(),
            dir: true,
            ..RowFacts::default()
        }],
        1,
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_ref().expect("grid pane");
            let held = &host.pane.held;
            let row = held.row(0).expect("drawn folder");
            let mut target = ListingRow::new(held.listing, 0, 0, row);
            let place = |shell: &Shell| {
                shell.panes[0]
                    .as_ref()
                    .expect("grid pane")
                    .pane
                    .place()
                    .to_owned()
            };
            shell.focus_side = 1;
            shell.grid_a11y_open(0, &target, window, cx);
            assert_eq!(place(shell), "/files");
            shell.focus_side = 0;
            target.name = "replacement".into();
            shell.grid_a11y_open(0, &target, window, cx);
            assert_eq!(place(shell), "/files");
            target.name = "child".into();
            shell.grid_a11y_open(0, &target, window, cx);
            assert_eq!(place(shell), "/files/child");
        });
    });
}

#[cfg(test)]
#[gpui::test]
fn grid_accessibility_click_reveals_a_visible_search_result(cx: &mut gpui::TestAppContext) {
    use crate::{
        backend::{Backend, Event},
        window::dispatch::test_shell::{land, open_root_with},
    };
    use flea::protocol::{Reply, RowFacts};

    let (shell, mut cx) = open_root_with(cx, r#""view":"grid","keys":"default""#, None);
    land(&shell, &mut cx, "/files", Vec::new(), 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.search_update(0, None, |search, host| search.open_query("hit", host), window, cx);
            let generation = shell.panes[0].as_ref().unwrap().search.owner.session.r#gen as usize;
            let listed = format!(r#"{{"t":"listed","path":"/files","n":1,"gen":{generation}}}"#);
            shell.receive(0, Backend::test_reply_line(&listed), window, cx);
            shell.receive(
                0,
                Event::Session {
                    generation,
                    reply: Reply::Rows {
                        start: 0,
                        listing: 2,
                        rows: vec![RowFacts { name: "sub/hit.txt".into(), ..RowFacts::default() }],
                    },
                },
                window,
                cx,
            );
            let searched = format!(r#"{{"t":"searched","n":1,"scanned":2,"ms":1,"cancelled":false,"gen":{generation},"walking":false}}"#);
            shell.receive(0, Backend::test_reply_line(&searched), window, cx);
        });
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.nav.gate.search);
            let grid = host.grid.as_ref().unwrap().state.borrow();
            let tile = grid.drawn_row(0).expect("visible search result tile");
            let held = &host.pane.held;
            let target =
                ListingRow::new(held.listing, tile.listing, tile.view, held.row(0).unwrap());
            drop(grid);
            shell.grid_a11y_open(0, &target, window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(
                host.pane.place(),
                "/files/sub",
                "Click reveals the result folder"
            );
            assert_eq!(
                host.nav.pending_select.as_deref(),
                Some("/files/sub/hit.txt")
            );
        });
    });
}

#[cfg(test)]
#[gpui::test]
fn grid_accessibility_exposes_localized_emblem_descriptions(cx: &mut gpui::TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root_with};
    use flea::protocol::RowFacts;
    use flea::ui_logic_plugin_settings::emblems::Emblem;
    use gpui::accesskit::Role as AkRole;

    let (shell, mut cx) = open_root_with(cx, r#""view":"grid","keys":"default""#, None);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            RowFacts {
                name: "plain.txt".into(),
                ..RowFacts::default()
            },
            RowFacts {
                name: "synced.txt".into(),
                emblems: [Some(Emblem::Synced), None],
                ..RowFacts::default()
            },
            RowFacts {
                name: "pair.txt".into(),
                emblems: [Some(Emblem::Syncing), Some(Emblem::Shared)],
                ..RowFacts::default()
            },
        ],
        1,
    );
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let update = window.last_a11y_update().expect("grid a11y update");
        let desc = |label: &str| {
            update
                .tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == AkRole::ListItem && node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing grid ListItem {label:?}"))
                .1
                .description()
                .map(str::to_owned)
        };
        assert_eq!(desc("plain.txt"), None);
        assert_eq!(desc("synced.txt").as_deref(), Some("Synced"));
        assert_eq!(desc("pair.txt").as_deref(), Some("Syncing, Shared"));
    });
}
