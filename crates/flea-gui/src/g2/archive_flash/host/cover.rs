//! One page at a time covers a pane's folder; a navigation on that pane leaves it, as Pane.qml's open does.
use super::*;
use crate::{navigation::Refusal, window::navigate::Step, window::startup::View};
use gpui::App;

/// The page standing over a pane's folder. Drawing, keys, the toolbar, tabs and hidden work all read this one owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cover {
    Trash,
    Flash,
    Shares,
}

impl Shell {
    pub(crate) fn cover(&self, side: usize) -> Option<Cover> {
        let archive = &self.operations.archive;
        if self.slots.covers[side].is_some() {
            Some(Cover::Trash)
        } else if side == 1 && self.view != View::Dual {
            None
        } else if archive.flash.shown() && archive.flash_side == side {
            Some(Cover::Flash)
        } else {
            (self.shares_side() == Some(side)).then_some(Cover::Shares)
        }
    }

    /// The cover, counting a Trash that owns the pane while its first read still leaves the folder drawn.
    pub(crate) fn held_cover(&self, side: usize, cx: &App) -> Option<Cover> {
        let opened = self
            .trash
            .as_ref()
            .is_some_and(|host| host.side == side && host.pane.read(cx).view().opened);
        opened.then_some(Cover::Trash).or_else(|| self.cover(side))
    }

    /// Trash owns this side but still waits for its first read, so the page it replaces stays drawn and takes no press.
    pub(crate) fn page_shield(&self, side: usize, cx: &App) -> Option<gpui::Div> {
        let trash = self.trash.as_ref()?;
        // Trash's own view is not drawn yet, so its keys reach the window through the shield.
        (self.held_cover(side, cx) != self.cover(side)).then(|| {
            let focus = &trash.pane.read(cx).focus;
            div().absolute().inset_0().track_focus(focus).occlude()
        })
    }

    /// The flash view stands over this side's pane, so the pane draws nothing under it.
    pub(crate) fn flash_covers(&self, side: usize) -> bool {
        self.cover(side) == Some(Cover::Flash)
    }

    // The pane whose folder the open share browser stands over, drawn or not.
    fn shares_side(&self) -> Option<usize> {
        let network = self.rail.as_ref()?.network.as_ref()?;
        self.network_origin_side(network.shares_over.get()?)
    }

    /// The flash pane holds the keys while its own pane is drawn and has them, never while the rail or the other pane does.
    pub(crate) fn flash_has_keys(&self, window: &Window, cx: &App) -> bool {
        let side = self.operations.archive.flash_side;
        self.held_cover(side, cx) == Some(Cover::Flash)
            && matches!(self.focus_view(window, cx), "list" | "")
            && (self.view != View::Dual || self.focus_side == side)
    }

    /// The one flash or share page is about to stand over `to`. A Trash waiting behind it on the other side
    /// draws its own page first, so the folder there never shows.
    pub(crate) fn page_moves(
        &mut self,
        page: Cover,
        to: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = 1 - to;
        if self.cover(from) == Some(page) {
            self.publish_waiting_trash(from, window, cx);
        }
    }

    /// Closes the flash or share page over this side; a write still running moves to the status line.
    pub(crate) fn close_page(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.shares_side() == Some(side)
            && let Some(network) = self.network()
        {
            let shares = network.shares.clone();
            shares.update(cx, |shares, cx| shares.close(cx));
        }
        self.close_flash(side, window, cx);
    }

    pub(crate) fn close_flash(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        let archive = &mut self.operations.archive;
        if archive.flash.shown() && archive.flash_side == side {
            let effects = archive.flash.close();
            self.archive_effects(side, effects, window, cx);
        }
    }

    /// Leaves whatever covers this side; false when Trash is asking a question and stays.
    pub(crate) fn leave_cover(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let left = self.leave_trash(side, window, cx);
        if left {
            self.close_page(side, window, cx);
        }
        left
    }

    /// Closes Trash over this side unless it is asking a question.
    pub(crate) fn leave_trash(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(host) = &self.trash
            && host.side == side
        {
            let view = host.pane.read(cx).view();
            if view.opened && view.confirming {
                return false;
            }
        }
        self.drop_trash(side, window, cx);
        true
    }

    /// Shows the flash view over this side in place of any other page, and says whether it did.
    /// A flash writing on the other side refuses, and so does a Trash that is asking a question.
    pub(crate) fn show_flash(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl FnOnce(&mut Flash) -> Vec<Effect>,
    ) -> bool {
        let archive = &self.operations.archive;
        if (archive.flash.running() || archive.flash.pending()) && archive.flash_side != side {
            let text = flea::ui_logic_archive_flash::flash::already_running(&self.locale.catalog);
            self.archive_effects(side, vec![Effect::Say { text, error: true }], window, cx);
            return false;
        }
        // Trash leaves first, also one still waiting to take this side over from a flash that stays open.
        if !self.leave_trash(side, window, cx) {
            return false;
        }
        if !self.flash_covers(side) {
            self.page_moves(Cover::Flash, side, window, cx);
            self.close_page(side, window, cx);
        }
        // Flash covers the folder without listing it, so a network open asked for earlier sees the move here.
        if let Some(under) = self.panes[side].as_mut() {
            under.pane.moves += 1;
        }
        self.operations.archive.flash_side = side;
        let effects = open(&mut self.operations.archive.flash);
        self.archive_effects(side, effects, window, cx);
        cx.notify();
        true
    }

    /// FlashHost.qml onFocusRailRequested: Tab from the flash pane hands the keys to the rail.
    pub(crate) fn flash_to_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(rail) = self
            .input
            .step("list", true)
            .filter(|stop| stop.name == "rail")
        else {
            return false;
        };
        let (handle, context) = (rail.handle.clone(), rail.context);
        window.focus(&handle, cx);
        self.keyboard.context = context;
        cx.notify();
        true
    }

    /// A press anywhere on the flash pane gives it the keys back, as a press on a pane focuses its list.
    pub(crate) fn flash_take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.flash_has_keys(window, cx) {
            return;
        }
        self.focus_side = self.operations.archive.flash_side;
        self.rail_focus(false, cx);
        window.focus(&self.focus, cx);
        self.keyboard.context = flea::keys::Context::Listing;
        cx.notify();
    }

    /// Pane.qml goBack and openParent leave the covering place and stop; open leaves it and goes on.
    pub(crate) fn covered_step(
        &mut self,
        side: usize,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<bool, Refusal>> {
        if self.held_cover(side, cx).is_some() {
            let stops = match step {
                Step::Back | Step::MouseBack | Step::Up => true,
                Step::Forward => return Some(Ok(false)),
                Step::Open(_) | Step::OpenCursor | Step::OpenPlace(_) => false,
                _ => return self.recent_step(side, step, window, cx),
            };
            if !self.leave_cover(side, window, cx) {
                return Some(Ok(false));
            }
            if stops {
                cx.notify();
                return Some(Ok(true));
            }
        }
        self.plugin_step(side, step, window, cx)
            .or_else(|| self.recent_step(side, step, window, cx))
    }
}
