//! Action wheel opening and target resolution from keyboard or pointer.
#[path = "wheel_snapshot.rs"]
mod wheel_snapshot;

use self::wheel_snapshot::snapshot_request;
use super::Order;
use crate::{
    g2::{
        action_wheel::model::{ActionWheel, Mode, Target, WheelCapture},
        context_menus::join::identity,
    },
    pane::states::Kind,
    state::Shell,
};
use flea::{
    keys::Context as Keys, ui_logic_print_convert::wheel as matrix,
    ui_logic_status_feedback::status::Hint,
};
use gpui::{Context, MouseDownEvent, Window};
use std::path::Path;

pub(super) fn run(
    shell: &mut Shell,
    order: &Order,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Order::Action(event) = order else {
        return false;
    };
    if event.context == Keys::Listing && event.action == "actionWheel" {
        shell.open_action_wheel_keyboard(window, cx);
        return true;
    }
    false
}

impl Shell {
    pub(crate) fn action_wheel_opened(&self) -> bool {
        self.action_wheel.as_ref().is_some_and(|wheel| wheel.opened)
    }

    pub(crate) fn close_action_wheel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(wheel) = self.action_wheel.as_mut() else {
            return false;
        };
        let was_open = wheel.close();
        let pending = wheel.pending.take();
        if !was_open && pending.is_none() {
            return false;
        }
        let info = wheel.capture.as_ref().map(|c| (c.side, c.id));
        if let Some((side, id)) = info {
            self.close_wheel_snapshot(side, id, cx);
            self.set_wheel_gate(side, false, window, cx);
        }
        cx.notify();
        true
    }

    pub(crate) fn open_action_wheel_keyboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.wheel_blocked(cx) {
            return;
        }
        let side = self.focus_side;
        self.open_action_wheel_at(side, None, None, window, cx);
    }

    pub(crate) fn action_wheel_pointer_open(
        &mut self,
        side: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.wheel_blocked(cx)
            || self.jobs_card_at(event.position, cx)
            || (side == 1 && self.view != crate::window::startup::View::Dual)
            || self.slots.covers[side].is_some()
            || self.flash_covers(side)
        {
            return false;
        }
        let Some(row) = self.wheel_pointer_hit(side, event, window) else {
            return false;
        };
        let at = Some((f32::from(event.position.x), f32::from(event.position.y)));
        self.open_action_wheel_at(side, row, at, window, cx);
        cx.stop_propagation();
        true
    }

    fn wheel_pointer_hit(
        &self,
        side: usize,
        event: &MouseDownEvent,
        window: &Window,
    ) -> Option<Option<usize>> {
        let host = self.panes[side].as_ref()?;
        match host.drawn_view {
            Some(drawn)
                if !host.drawn_list
                    && (host.pane.state.kind == Kind::Locked
                        || (host.pane.state.kind == Kind::Empty
                            && matches!(
                                drawn,
                                crate::window::startup::View::List
                                    | crate::window::startup::View::Dual
                                    | crate::window::startup::View::Grid
                            ))) =>
            {
                let geometry = self.geometry(window);
                let strip = self.slots.strip_height_for(side);
                let pane = if drawn == crate::window::startup::View::Grid {
                    let mut pane = geometry.panes[side];
                    pane.y += strip;
                    pane.height = (pane.height - strip).max(0.);
                    pane
                } else {
                    geometry.rows(side, self.view == crate::window::startup::View::Dual, strip)
                };
                let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                (x >= pane.x && x < pane.x + pane.width && y >= pane.y && y < pane.y + pane.height)
                    .then_some(None)
            }
            Some(crate::window::startup::View::List | crate::window::startup::View::Dual) => {
                let frame = host
                    .input
                    .drawn
                    .map(|drawn| drawn.frame)
                    .or(host.input.frame)?;
                if frame.listing != host.pane.held.listing
                    || !frame.bounds.contains(&event.position)
                    || frame.in_lane(event.position)
                {
                    return None;
                }
                Some(
                    frame
                        .row_at(event.position)
                        .and_then(|r| host.input.drawn_row(r)),
                )
            }
            Some(crate::window::startup::View::Grid) => {
                let grid = host.grid.as_ref()?;
                let state = grid.state.borrow();
                if state
                    .frame_held
                    .as_ref()
                    .is_none_or(|held| held.listing != host.pane.held.listing)
                    || !state.bounds.contains(&event.position)
                {
                    return None;
                }
                let at = event.position - state.bounds.origin;
                Some(
                    state
                        .tile_at(f32::from(at.x), f32::from(at.y))
                        .and_then(|hit| {
                            state
                                .drawn()
                                .iter()
                                .find(|drawn| drawn.view == hit)
                                .map(|drawn| drawn.listing)
                        }),
                )
            }
            _ => None,
        }
    }

    pub(crate) fn open_action_wheel_at(
        &mut self,
        side: usize,
        clicked_row: Option<usize>,
        at: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slow_cancel();
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.stopped || host.pane.busy() {
            return;
        }
        if let Some(row) = clicked_row {
            if host.pane.held.row(row).is_none() {
                return;
            }
            if !host.selected.is_empty() && !host.selected.contains(&row) {
                host.input.selection.clear(&mut host.selected);
                host.nav.landed = None;
            }
            host.pane.cursor = row;
        }
        if host.pane.held.row(host.pane.cursor).is_none() && host.selected.is_empty() {
            let text = self.locale.catalog.tr("menu.refusal.nocursor");
            host.status = text.clone().into();
            self.status_messages(cx, |messages, now| {
                messages.say(&text, false, "", Hint::None, now)
            });
            cx.notify();
            return;
        }
        self.menu.sequence += 1;
        let snapshot_id = self.menu.sequence;
        let target = self.wheel_target(side, snapshot_id);
        let request = snapshot_request(&target.capture);
        let viewport = window.viewport_size();
        let wheel = self.action_wheel.get_or_insert_with(ActionWheel::default);
        wheel.open_at(
            target,
            at,
            (f32::from(viewport.width), f32::from(viewport.height)),
            Mode::Actions,
        );
        self.focus_side = side;
        self.set_wheel_gate(side, true, window, cx);
        self.menu_send(side, request, cx);
        cx.notify();
    }

    fn wheel_target(&self, side: usize, id: u64) -> Target {
        let Some(host) = self.panes[side].as_ref() else {
            return Target {
                side,
                path: None,
                ext: None,
                capture: WheelCapture::default(),
            };
        };
        let rows = if host.selected.is_empty() {
            host.pane
                .held
                .row(host.pane.cursor)
                .map(|_| vec![host.pane.cursor])
                .unwrap_or_default()
        } else {
            host.selected.clone()
        };
        let held_paths = rows
            .iter()
            .filter_map(|&idx| host.pane.held.row(idx))
            .map(|row| {
                Path::new(&host.path)
                    .join(&row.name)
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let capture = WheelCapture {
            side,
            id,
            listing: host.pane.held.listing,
            rows,
            cursor: host.pane.cursor,
            path: host.path.clone(),
            identity: identity(host, side, false),
            held_paths,
            snapshot_paths: None,
            ready: false,
            failed: false,
        };
        let idx = if host.selected.len() > 1 {
            None
        } else if host.selected.len() == 1 {
            Some(host.selected[0])
        } else {
            Some(host.pane.cursor)
        };
        let row = idx.and_then(|i| host.pane.held.row(i));
        match row {
            Some(row) if !row.dir => {
                let path = Path::new(&host.path)
                    .join(&row.name)
                    .to_string_lossy()
                    .into_owned();
                let ext = matrix::extension_of(&row.name);
                Target {
                    side,
                    path: Some(path),
                    ext: (!ext.is_empty()).then_some(ext),
                    capture,
                }
            }
            _ => Target {
                side,
                path: None,
                ext: None,
                capture,
            },
        }
    }
}
