//! The settled List's visible folder sizes, using the existing backend walker and bounded planner.
use super::pane::Held;
use crate::{
    navigation::sort::{DirSizes, Size},
    pane::requests::RowAction,
    state::Shell,
    window::startup::View,
};
use flea::jsondoc::Json;
use gpui::{Context, Window};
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

pub(crate) fn parse(document: &Json) -> Result<Option<Reply>, String> {
    let text = |key| {
        document
            .get(key)
            .and_then(Json::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} must be a string"))
    };
    let unsigned = |key| match document.get(key) {
        Some(Json::Num(value)) => value
            .parse::<u64>()
            .map_err(|_| format!("{key} must be an unsigned integer")),
        _ => Err(format!("{key} must be an unsigned integer")),
    };
    Ok(match document.get("t").and_then(Json::as_str) {
        Some("fsinfo") => Some(Reply::Filesystem {
            path: text("path")?,
            class: text("class")?,
        }),
        Some("dirsized") => Some(Reply::Sized {
            listing: document
                .get("listing")
                .map(|_| {
                    unsigned("listing").and_then(|value| {
                        usize::try_from(value).map_err(|_| "listing must fit an index".into())
                    })
                })
                .transpose()?,
            row: usize::try_from(unsigned("row")?).map_err(|_| "row must fit an index")?,
            size: Size {
                bytes: unsigned("bytes")?,
                partial: document
                    .get("partial")
                    .and_then(Json::as_bool)
                    .ok_or("partial must be a boolean")?,
            },
            took: rest::took(document),
        }),
        _ => None,
    })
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
    drawn: Option<View>,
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
            drawn: host.drawn_view,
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
            .map(|size| size.bytes)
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
            && (side == 0 || self.view == View::Dual);
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(backend) = &host.backend else {
            host.sizes.forget();
            host.sizes.discard_cancelled(&mut host.list.borrow_mut());
            return;
        };
        if !visible || host.stopped || host.pane.state.search {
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
            self.slots.strip_height,
            &self.launch.settings.data,
        );
        let current = &host.pane.held;
        let state = &mut host.sizes;
        // Every new answer, a re-list's first or a later window on the same listing, installs its own inline sizes.
        let fresh = !Rc::ptr_eq(&state.held, current);
        if state.held.listing != current.listing || state.path != host.path {
            let carries = state.path == host.path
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
                state.class = None;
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
        if !state.asked_fs {
            if let Err(error) = backend.list_details(r#"{"c":"fsinfo"}"#) {
                host.record_error(error, &self.locale);
                return;
            }
            state.asked_fs = true;
        }
        if state.key.as_ref() == Some(&key) {
            return;
        }
        if !host.sizes.waiting.is_empty() {
            let visible = demand::visible(host, self.view == View::Columns);
            match host
                .sizes
                .retain_visible(backend, &visible, host.nav.order.key == "size")
            {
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
            self.slots.strip_height,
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
        match host
            .sizes
            .retain_visible(backend, &visible, host.nav.order.key == "size")
        {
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
        match backend.rows(
            "dirsize",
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
