use super::*;

impl Shell {
    pub(crate) fn sync_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let geometry = self.geometry(window);
        let visible = self.view == View::Columns;
        let folder_mtimes = flea::ui_logic_settings_pages::pages::is_true(
            &self.launch.settings.data,
            &["display", "customIcons"],
        );
        let preview_settings =
            crate::window::selection_preview::host::settings(&self.launch.settings.data);
        let preview_share = f64::from(crate::window::selection_preview::host::share(
            &self.launch.settings.data,
        ));
        let preview_tracks =
            crate::window::selection_preview::host::tracks(&self.launch.settings.data);
        let limit = Some(self.launch.settings.columns as f64);
        let width = geometry.panes[0].width;
        let height =
            (geometry.panes[0].height - self.slots.strip_height - self.columns_search_strip(0))
                .max(0.);
        let Some(host) = self.panes[0].as_mut() else {
            return;
        };
        if visible {
            let landing = host.landing_height(
                View::Columns,
                geometry.content_height(View::List, self.slots.strip_height),
                height,
            );
            host.pane.set_height(landing);
        }
        if host.columns.is_none() && visible {
            host.columns = Some(Columns::new(width, height, &self.launch.settings));
        }
        if let Some(columns) = &mut host.columns {
            if columns.area.share != preview_share {
                columns.area.set_share(preview_share);
                columns.seen = None;
            }
            if columns.area.weights != preview_tracks {
                columns.area.set_weights(preview_tracks);
                columns.seen = None;
            }
            // ColumnsArea.columnsLimit: a Settings change re-lays the drawn columns live.
            columns.set_limit(limit);
            if columns.area.settings != preview_settings {
                columns.area.settings = preview_settings;
                columns.seen = None;
            }
        }
        let revision = self.locale.revision;
        let now = host.pane.now();
        let held = host.pane.held.clone();
        let filter = host.filter.shown.as_ref().map(|rows| rows.as_ptr());
        with_area(host, |columns, pane, ports| {
            let key = Seen {
                cursor: pane.cursor,
                listing: pane.listing,
                first: pane.lens.first,
                in_flight: pane.in_flight,
                hidden: pane.lens.hidden,
                hidden_last: pane.lens.hidden_last,
                visible,
                width,
                height,
                revision,
                orders: std::array::from_fn(|at| {
                    columns
                        .area
                        .drawn
                        .get(at)
                        .and_then(|path| (pane.lens.orders)(path))
                }),
                filter,
                settling: columns.area.defer_cursor,
            };
            let icon_times_changed = visible && columns.area.folder_mtimes != folder_mtimes;
            let refresh_times = icon_times_changed && folder_mtimes && columns.area.visible;
            if !icon_times_changed
                && columns.seen == Some(key)
                && columns.path == pane.lens.here
                && std::rc::Rc::ptr_eq(&columns.held, &held)
            {
                return;
            }
            columns.seen = Some(key);
            columns.held = held;
            let was_visible = columns.area.visible;
            if !visible {
                columns.scroll = Default::default();
                columns.neighbour_tap = None;
                if was_visible {
                    columns.area.peeks.retain_paths(&columns.area.drawn);
                }
                columns.area.set_visible(false, &pane, ports, now);
                columns.area.drawn.clear();
                columns.timer = None;
                columns.entering = false;
                columns.arm_entry = true;
                columns.painters.park();
                for since in &columns.loading_since {
                    since.set(None);
                }
                columns.paint_pending.set(false);
                for hero in columns.heroes.iter().flatten() {
                    hero.update(cx, |hero, cx| hero.hide(cx));
                }
                columns.shown = Default::default();
                return;
            }
            columns.area.folder_mtimes = folder_mtimes;
            columns.area.resize(width, height);
            if !was_visible {
                columns.area.set_visible(true, &pane, ports, now);
            }
            if columns.path != pane.lens.here {
                if !columns.path.is_empty() {
                    columns.area.path_landed(&pane, ports, now);
                }
                columns.path = pane.lens.here.to_owned();
            }
            columns.area.orders_changed(&pane.lens);
            columns.area.flight_ended(&pane, ports, now);
            columns.area.sync(&pane, ports, now);
            if refresh_times {
                for path in columns.area.drawn.clone() {
                    columns.area.changed(&path, &pane.lens);
                }
            }
            if std::mem::take(&mut columns.arm_entry) {
                columns.hold_entry(&pane, now);
            }
        });
        flush(host, &self.locale);
        self.arm_columns(window, cx);
        self.persist_columns_edge(0, window, cx);
    }
}
