//! The settled List's visible folder sizes, using the existing backend walker and bounded planner.
use super::pane::Held;
use crate::{
    navigation::sort::{DirSizes, Size},
    pane::requests::RowAction,
    state::Shell,
    window::startup::View,
};
use flea::{jsondoc::Json, ui_logic_settings_pages::FolderSize};
use gpui::{Context, Window};
pub(crate) use paint::parse;
use std::rc::Rc;

#[path = "sizes_demand.rs"]
mod demand;

#[path = "sizes_rest.rs"]
mod rest;

#[path = "sizes_settle.rs"]
mod settle;

#[path = "sizes_paint.rs"]
mod paint;

#[path = "sizes_order.rs"]
mod order;

// ui/Pane.qml: the first rest is 70 ms, subsequent rests 120 ms, with 240 answered rows.
const FIRST_MS: u64 = 70;
const SETTLE_MS: u64 = 120;
const CAP: usize = 240;

#[derive(Debug)]
pub enum Reply {
    Filesystem {
        path: String,
        class: String,
    },
    Sized {
        listing: Option<usize>,
        row: usize,
        size: Size,
        took: std::time::Duration,
    },
}

#[derive(Clone, PartialEq)]
struct Key {
    listing: usize,
    scroll: u32,
    width: u32,
    height: u32,
    typeface: super::Typeface,
    row: u32,
    held: usize,
    count: usize,
    identity: usize,
    switched: super::columns::Switched,
    stored: super::columns::StoredWidths,
    strip: u32,
    dual: bool,
    hidden: bool,
    drawn: Option<View>,
    folder_size: FolderSize,
}

impl Key {
    fn read(
        host: &crate::window::pane::PaneHost,
        pane: crate::window::composition::Rect,
        dual: bool,
        strip: f32,
        settings: &Json,
    ) -> Self {
        let held = &host.pane.held;
        let list = host.list.borrow();
        Self {
            listing: held.listing,
            scroll: host.pane.scroll_y.to_bits(),
            width: pane.width.to_bits(),
            height: pane.height.to_bits(),
            typeface: list.typeface.clone(),
            row: list.file_metrics().row.to_bits(),
            held: held.start,
            count: held.rows.len(),
            identity: Rc::as_ptr(held) as usize,
            switched: super::columns::Switched::from_settings(settings),
            stored: super::columns::StoredWidths::from_settings(settings),
            strip: strip.to_bits(),
            dual,
            hidden: host.nav.folders.borrow().hidden,
            drawn: host.drawn_view,
            folder_size: FolderSize::from_settings(settings),
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    held: Rc<Held>,
    path: String,
    class: Option<(String, String)>,
    asked_fs: bool,
    asked_sizes: bool,
    paint_dirty: bool,
    pub(super) mode: FolderSize,
    sizes: DirSizes,
    waiting: Vec<usize>,
    size_order: order::Guard,
    key: Option<Key>,
    task: Option<settle::Pending>,
    rests: rest::Rests,
    /// Backend.qml dirSizeRequests: every non-empty dirsize line this pane's backend was sent.
    pub requests: usize,
    /// Every dirsizecancel line the backend took, so a scroll that drops waiting walks can be counted (GPUI-only dirSizeCancels).
    pub cancels: usize,
}

#[cfg(test)]
impl State {
    /// A held listing with one answered folder walk, as a dirsized reply leaves it.
    pub(crate) fn walked_fixture(held: Rc<Held>, row: usize, size: Size) -> Self {
        let mut sizes = DirSizes::default();
        sizes.remember(row, size, CAP);
        Self {
            held,
            sizes,
            ..Self::default()
        }
    }

    /// A ready operation fixture retains the listing and its already-answered filesystem class.
    pub(crate) fn settled_fixture(held: Rc<Held>, path: String, class: &str) -> Self {
        Self {
            held,
            class: Some((path.clone(), class.into())),
            path,
            asked_fs: true,
            ..Self::default()
        }
    }
}

impl State {
    pub(crate) fn size_order_landed(&mut self, correction: bool) {
        self.size_order.landed(correction, self.held.rows.len());
    }

    pub(crate) fn size_sort_sent(&mut self) {
        self.size_order.sent();
    }

    pub(crate) fn size_sort_abandoned(&mut self, gated: bool) {
        self.size_order.abandon(gated);
    }

    /// A folder's finished walk for one row of the held listing; a partial or missing walk has no size to state.
    pub(crate) fn walked(&self, listing: usize, row: usize) -> Option<u64> {
        self.sizes
            .size_for(row)
            .filter(|size| self.held.listing == listing && !size.partial)
            .and_then(Size::byte_count)
    }

    /// The pane's asked and answered folder walks, which the dirSizeState reader writes out.
    pub(crate) fn dir_sizes(&self) -> &DirSizes {
        &self.sizes
    }

    /// The shown folder's filesystem class word, once the backend has answered for it.
    pub(crate) fn class(&self) -> Option<&str> {
        self.class.as_ref().map(|(_, class)| class.as_str())
    }
}

impl Shell {
    pub(crate) fn sync_list_sizes(&mut self, side: usize, window: &Window, cx: &mut Context<Self>) {
        let geometry = self.geometry(window);
        let visible = matches!(self.view, View::List | View::Dual | View::Columns)
            && (side == 0 || self.view == View::Dual)
            && self.cover(side).is_none();
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(backend) = &host.backend else {
            host.sizes.forget();
            host.sizes.discard_cancelled(&mut host.list.borrow_mut());
            return;
        };
        if !visible || host.stopped || host.pane.state.search {
            if !host.stopped && !host.pane.state.search && !host.pane.busy() {
                let class = self.surfaces[side].filesystem.accepted_class(&host.path);
                host.sizes.sync_path_class(&host.path, class);
            }
            host.sizes.cancel(backend);
            host.sizes.discard_cancelled(&mut host.list.borrow_mut());
            return;
        }
        if host.pane.busy() {
            if host.pane.swap.retains_rows()
                && host.pane.place() == host.path
                && host.sizes.path == host.path
            {
                let now = cx.background_executor().now();
                host.sizes.cut(backend, host.pane.swap.watched(), now);
            } else {
                host.sizes.cancel(backend);
                host.sizes.discard_cancelled(&mut host.list.borrow_mut());
                return;
            }
        }
        let key = Key::read(
            host,
            geometry.panes[side],
            self.view == View::Dual,
            self.slots.strip_height_for(side),
            &self.launch.settings.data,
        );
        let current = &host.pane.held;
        let state = &mut host.sizes;
        let hidden_toggled = state.mode == FolderSize::Items
            && state
                .key
                .as_ref()
                .is_some_and(|prev| prev.hidden != key.hidden);
        if state.mode != key.folder_size {
            state.switch_mode(key.folder_size, backend, &mut host.list.borrow_mut());
        } else if hidden_toggled {
            state.cancel(backend);
            state.reset_mode(key.folder_size, &mut host.list.borrow_mut());
        }
        // Every new answer, a re-list's first or a later window on the same listing, installs its own inline sizes.
        let fresh = !Rc::ptr_eq(&state.held, current);
        if state.held.listing != current.listing || state.path != host.path {
            let carries = state.path == host.path
                && !hidden_toggled
                && (self.view == View::Columns || key.switched.on(super::columns::Column::Size));
            let carried = carries.then(|| {
                state.sizes.relisted(
                    &state.held.rows,
                    state.held.start,
                    &current.rows,
                    current.start,
                    CAP,
                )
            });
            state.relisted(&host.pane, &host.path, cx.background_executor().now());
            state.cancel(backend);
            if state.path != host.path {
                state.sync_path_class(&host.path, None);
            }
            state.sizes = carried.unwrap_or_default();
            state.path = host.path.clone();
            state.asked_fs = false;
            state.asked_sizes = false;
        }
        if fresh {
            state.install_held(current, &mut host.list.borrow_mut());
        }
        if host.pane.busy() {
            return;
        }
        let class = self.surfaces[side].filesystem.accepted_class(&host.path);
        state.adopt_class(&host.path, class);
        if !state.asked_fs {
            if self.surfaces[side].filesystem.requested(&host.pane) {
                state.asked_fs = true;
            } else if let Err(error) = backend.list_details(r#"{"c":"fsinfo"}"#) {
                host.record_error(error, &self.locale);
                return;
            } else {
                state.asked_fs = true;
            }
        }
        if state.key.as_ref() == Some(&key) {
            return;
        }
        if !host.sizes.waiting.is_empty() {
            let visible = demand::visible(host, self.view == View::Columns);
            match host.sizes.retain_visible(
                backend,
                &visible,
                host.sizes.mode == FolderSize::Size && host.nav.order.key == "size",
            ) {
                Ok(true) => Self::defer_size_order(side, window, cx),
                Ok(false) => {}
                Err(error) => host.record_error(error, &self.locale),
            }
        }
        host.sizes.discard_cancelled(&mut host.list.borrow_mut());
        let state = &mut host.sizes;
        state.key = Some(key);
        let delay = if state.asked_sizes {
            SETTLE_MS
        } else {
            FIRST_MS
        };
        settle::arm(&mut state.task, delay, side, window, cx);
    }

    fn defer_size_order(side: usize, window: &Window, cx: &mut Context<Self>) {
        cx.defer_in(window, move |shell, window, cx| {
            shell.settle_size_order(side, window, cx)
        });
    }

    fn ask_list_sizes(&mut self, side: usize, key: Key, window: &Window, cx: &mut Context<Self>) {
        if !matches!(self.view, View::List | View::Dual | View::Columns)
            || (side == 1 && self.view != View::Dual)
        {
            return;
        }
        let geometry = self.geometry(window);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(backend) = &host.backend else { return };
        let current = Key::read(
            host,
            geometry.panes[side],
            self.view == View::Dual,
            self.slots.strip_height_for(side),
            &self.launch.settings.data,
        );
        if host.pane.busy()
            || host.stopped
            || host.pane.state.search
            || host.sizes.key.as_ref() != Some(&key)
            || key != current
        {
            return;
        }
        host.sizes.task = None;
        let visible = demand::visible(host, self.view == View::Columns);
        match host.sizes.retain_visible(
            backend,
            &visible,
            host.sizes.mode == FolderSize::Size && host.nav.order.key == "size",
        ) {
            Ok(true) => Self::defer_size_order(side, window, cx),
            Ok(false) => {}
            Err(error) => {
                host.record_error(error, &self.locale);
                cx.notify();
                return;
            }
        }
        host.sizes.paint_dirty |= host.sizes.sizes.retain_previous(&visible);
        host.sizes.discard_cancelled(&mut host.list.borrow_mut());
        let held = &host.pane.held;
        let ask: Vec<_> = visible
            .into_iter()
            .filter(|row| !host.sizes.waiting.contains(row))
            .flat_map(|row| host.sizes.sizes.plan(&held.rows, held.start, row, row))
            .collect();
        let ask = rest::ready(&mut host.sizes, ask, side, window, cx);
        if ask.is_empty() {
            return;
        }
        let command = match (host.sizes.mode, host.nav.folders.borrow().hidden) {
            (FolderSize::Size, _) => "dirsize",
            (FolderSize::Items, false) => "diritems",
            (FolderSize::Items, true) => "diritems_hidden",
        };
        match backend.rows(
            command,
            RowAction {
                listing: held.listing,
                rows: ask.clone(),
            },
        ) {
            Ok(()) => {
                host.sizes.requests += 1;
                host.sizes.asked_sizes = true;
                host.sizes.sizes.applied(&ask);
                host.sizes.waiting.extend(ask);
            }
            Err(error) => {
                host.record_error(error, &self.locale);
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
#[path = "sizes_window_tests.rs"]
mod window_tests;

#[cfg(test)]
#[path = "sizes_relist_tests.rs"]
mod relist_tests;

#[cfg(test)]
#[path = "sizes_items_tests.rs"]
mod items_tests;
