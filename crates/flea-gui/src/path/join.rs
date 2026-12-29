//! One window joins the path and toolbar producers to its pane navigation and action owners.
use super::{
    chrome::{ChromeView, Inputs, PanePath},
    history,
    rank::Jump,
    view::{Out, PathView},
};
use crate::{
    g2::archive_flash::Cover,
    state::Shell,
    window::{navigate::Step, startup::View},
};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{AppContext, Context, Entity, Subscription, Window};

#[derive(Default)]
pub struct Chrome {
    pub view: Option<Entity<ChromeView>>,
    pub panes: [Option<Entity<PanePath>>; 2],
    pub aliases: Vec<super::crumbs::Alias>,
    pub(crate) saved_labels: std::collections::HashMap<String, String>,
    /// The network service sets this when it subscribes to `NetworkPath`; until then a typed address is refused with a sentence.
    pub network: bool,
    /// The recent history file as the jump last read it.
    pub history: crate::window::path_host::Stamp,
    /// History reads not answered yet, each a frame still to come.
    pub waiting: usize,
    pub(crate) window_controls: crate::window::window_controls::Host,
    /// Each side's jump asks not answered yet; a lost backend owes none.
    pub jumps: [usize; 2],
    home: gpui::SharedString,
    cover: CoverName,
    subscriptions: Vec<Subscription>,
}

/// The covering page's title as last resolved, so an unchanged frame builds no string.
#[derive(Default)]
struct CoverName {
    // The page, its locale revision and, for a share browser, which listing it shows.
    key: Option<(Cover, u64, u64)>,
    text: gpui::SharedString,
}

/// A typed network address keeps the originating pane when the network service takes it.
#[derive(Clone, Debug)]
pub struct NetworkPath {
    pub side: usize,
    pub uri: String,
}

impl gpui::EventEmitter<NetworkPath> for Shell {}

impl Shell {
    pub(crate) fn path_holds_keyboard(&self, window: &Window, cx: &gpui::App) -> bool {
        self.chrome.view.as_ref().is_some_and(|chrome| {
            chrome.read_with(cx, |chrome, cx| {
                chrome
                    .path
                    .read_with(cx, |path, _| path.holds_keyboard(window))
            })
        })
    }

    pub(crate) fn sync_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.focus_side;
        if self.panes[side].is_none() {
            return;
        }
        // The buttons answer to the page that has the keys, as their actions do; the title names the page drawn.
        let covered = self.held_cover(side, cx).is_some();
        let sidebar = self.rail_hidden(cx).then_some(false);
        let buttons = self.window_buttons(sidebar.is_some(), window, cx);
        let live = !self.modal_card_holds_keyboard(cx);
        let titled = buttons.is_some_and(|buttons| buttons.layout.count() > 0);
        let shaded = titled && (!live || self.quick_look_open(cx));
        let host = self.panes[side].as_ref().expect("focused pane");
        let inputs = Inputs {
            view: self.view,
            preview: self.launch.settings.render().preview(self.view),
            sidebar,
            // Back and Up close Recent onto the folder it opened over, so both stand at full ink there, as v0.3.12 draws them.
            // A cover has one way out, Back, and nothing in it to filter or sort.
            back: covered || !host.nav.history.back.is_empty() || host.recent.on,
            up: !covered && (host.nav.can_go_up(&host.pane) || host.recent.on),
            filter: !covered && !host.search.owner.active() && !host.pane.state.search,
            sort: !covered && !host.search.owner.active() && !host.pane.state.search,
            covered,
            live,
            shaded,
            corner: self.corner,
            window: buttons,
        };
        if self.chrome.view.is_none() {
            self.chrome.home = std::env::var("HOME").unwrap_or_default().into();
            let favourites = history::favourites(&self.launch.settings.data);
            let path = cx.new(|cx| {
                let mut view =
                    PathView::new(self.locale.catalog.clone(), Box::new(Jump::default()), cx);
                view.set_favourites(favourites);
                view
            });
            self.chrome.subscriptions.push(cx.subscribe_in(
                &path,
                window,
                |shell, _, out, window, cx| shell.path_out(out, window, cx),
            ));
            let view = cx.new(|cx| ChromeView::new(path, inputs, cx));
            view.read(cx).frame.borrow_mut().cover = self.settings.cover.clone();
            self.chrome.subscriptions.push(cx.subscribe_in(
                &view,
                window,
                |shell, _, action, window, cx| shell.chrome_action(action, window, cx),
            ));
            self.slots.chrome = Some(view.clone().into());
            self.chrome.view = Some(view);
        }
        let chrome = self.chrome.view.clone().expect("mounted chrome");
        let left = chrome
            .read(cx)
            .focus
            .iter()
            .enumerate()
            .any(|(index, focus)| !inputs.holds(index) && focus.is_focused(window));
        if left {
            window.focus(&self.overlay_return_focus(cx), cx);
            self.keyboard.context = flea::keys::Context::Listing;
        }
        self.sync_chrome_stops(window, cx);
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        self.name_cover(side, cx);
        let host = self.panes[side].as_ref().expect("focused pane");
        let face = self.active_typeface();
        let shown = path.read(cx);
        let window_extra = inputs.window_extra();
        let address_path = self.launch.settings.render().address_path;
        let dual = self.view == View::Dual;
        let titled = self.cover(side).is_some();
        let copy_mark = !dual && !titled;
        let failed = host.nav.path_failed(&host.pane);
        let show_hidden = host.nav.folders.borrow().hidden;
        let first = host.pane.first_count();
        let git_label = if titled { "" } else { &host.git.paint.label };
        let cover = &self.chrome.cover.text;
        let before = &shown.inputs;
        let changed = before.git_label != git_label
            || before.cover != *cover
            || before.paths != self.path_labels
            || before.home != self.chrome.home
            || before.aliases != self.chrome.aliases
            || before.side != side
            || before.dual != dual
            || before.failed != failed
            || before.show_hidden != show_hidden
            || before.blocked == inputs.live
            || before.address_path != address_path
            || before.elide_start
            || before.copy_mark != copy_mark
            || before.sidebar_mark != inputs.sidebar.is_some()
            || before.window_extra != window_extra
            || before.first != first;
        let clearance = self.geometry(window).status.height;
        if changed
            || shown.corner != self.corner
            || shown.clearance != clearance
            || shown.paint.borrow().typeface != face
        {
            let path_inputs = super::view::Inputs {
                git_label: git_label.to_owned(),
                paths: self.path_labels.clone(),
                cover: cover.clone(),
                home: self.chrome.home.clone(),
                aliases: self.chrome.aliases.clone(),
                side,
                dual,
                failed,
                show_hidden,
                blocked: !inputs.live,
                address_path,
                elide_start: false,
                copy_mark,
                sidebar_mark: inputs.sidebar.is_some(),
                window_extra,
                first,
            };
            path.update(cx, |view, cx| {
                if view.paint.borrow_mut().set_typeface(face) {
                    cx.notify();
                }
                if view.inputs.side != side || view.inputs.dual != dual {
                    view.close(cx);
                }
                view.corner = self.corner;
                view.clearance = clearance;
                view.sync_frame(path_inputs);
            });
            self.refresh_shared_slots();
        }
        if changed || chrome.read(cx).inputs != inputs {
            chrome.update(cx, |view, _| view.inputs = inputs);
            self.refresh_shared_slots();
        }
        for side in 0..2 {
            if self.view == View::Dual && self.chrome.panes[side].is_none() {
                let strip = cx.new(|_| PanePath {
                    path: path.clone(),
                    side,
                });
                self.slots.paths[side] = Some(strip.clone().into());
                self.chrome.panes[side] = Some(strip);
            }
        }
    }

    // The toolbar names the page over the folder in place of the path.
    fn name_cover(&mut self, side: usize, cx: &gpui::App) {
        let network = self.rail.as_ref().and_then(|join| join.network.as_ref());
        let shares = network.map(|network| &network.shares.read(cx).model);
        let key = self.cover(side).map(|cover| {
            let listing = shares.filter(|_| cover == Cover::Shares);
            let listing = listing.map_or(0, |model| model.generation);
            (cover, self.locale.revision, listing)
        });
        if self.chrome.cover.key == key {
            return;
        }
        let text = match key {
            None => Default::default(),
            Some((Cover::Trash, ..)) => self.locale.catalog.tr("trash.title").into(),
            Some((Cover::Flash, ..)) => self.locale.catalog.tr("archive.flash.title").into(),
            Some((Cover::Shares, ..)) => {
                shares.map_or_else(Default::default, |model| model.label.clone().into())
            }
        };
        self.chrome.cover = CoverName { key, text };
    }

    pub(crate) fn sync_chrome_probe(&mut self, cx: &mut Context<Self>) {
        let Some(chrome) = &self.chrome.view else {
            return;
        };
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        let probe = self
            .visual
            .pending
            .as_ref()
            .map(|_| self.visual.probe.clone());
        if path.read(cx).probe != probe {
            path.update(cx, |view, _| view.probe = probe);
            self.refresh_shared_slots();
        }
    }

    fn path_out(&mut self, out: &Out, window: &mut Window, cx: &mut Context<Self>) {
        match out {
            Out::Open { side, path } => {
                let _ = self.user_step(*side, Step::Open(path.clone()), window, cx);
            }
            Out::Focus(side) => self.focus_pane(*side, cx),
            Out::Network(uri) if self.chrome.network => cx.emit(NetworkPath {
                side: self.focus_side,
                uri: uri.clone(),
            }),
            Out::Network(_) => {
                let text = super::Said::NetworkUnavailable.text(&self.locale.catalog);
                if let Some(host) = self.panes[self.focus_side].as_mut() {
                    host.status = text.clone().into();
                }
                self.status_messages(cx, |messages, now| {
                    messages.say(&text, true, "", Hint::None, now);
                });
                cx.notify();
            }
            Out::Said(message) => {
                if let Some(host) = self.panes[self.focus_side].as_mut() {
                    host.status = message.clone().into();
                }
                self.status_messages(cx, |messages, now| {
                    messages.say(message, false, "", Hint::None, now);
                });
                cx.notify();
            }
            Out::Closed => {
                self.focus_pane(self.focus_side, cx);
                // Under a covering page (Trash) the keys go back to that page's list, never the hidden folder's.
                window.focus(&self.overlay_return_focus(cx), cx);
                self.check_history(cx);
            }
            Out::Send { side, line } => {
                if let Some(host) = self.panes.get_mut(*side).and_then(Option::as_mut)
                    && let Some(backend) = &host.backend
                {
                    match backend.path_line(line.clone()) {
                        // Every jump line earns exactly one jumped reply, so the scene waits for it.
                        Ok(()) if super::is_jump_line(line) => self.chrome.jumps[*side] += 1,
                        Ok(()) => {}
                        Err(error) => host.record_error(error, &self.locale),
                    }
                }
            }
            Out::ReadHistory => self.read_history(cx),
            Out::Editing => self.user_keys.goto.cancel(),
        }
    }

    /// The favourites the jump ranks first follow each accepted ui state.
    pub(crate) fn path_favourites(&mut self, state: &flea::jsondoc::Json, cx: &mut Context<Self>) {
        self.relabel_path_aliases(state);
        let Some(chrome) = &self.chrome.view else {
            return;
        };
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        let favourites = history::favourites(state);
        path.update(cx, |view, _| view.set_favourites(favourites));
    }

    /// The recent history, read and parsed on a worker; the jump's whole ask waits for it.
    fn read_history(&mut self, cx: &mut Context<Self>) {
        let read = cx
            .background_executor()
            .spawn(async move { crate::window::path_host::load(crate::window::path_host::file()) });
        self.chrome.waiting += 1;
        cx.spawn(async move |this, cx| {
            let (stamp, paths) = read.await;
            let _ = this.update(cx, |shell, cx| {
                shell.chrome.waiting = shell.chrome.waiting.saturating_sub(1);
                shell.chrome.history = stamp;
                if let Some(chrome) = &shell.chrome.view {
                    let path = chrome.read_with(cx, |view, _| view.path.clone());
                    path.update(cx, |view, cx| view.history_read(paths, cx));
                }
            });
        })
        .detach();
    }

    /// After each edit the file is stated on a worker, so the next open reads it again only when it changed.
    fn check_history(&mut self, cx: &mut Context<Self>) {
        let check = cx.background_executor().spawn(async move {
            crate::window::path_host::stamp(crate::window::path_host::file())
        });
        cx.spawn(async move |this, cx| {
            let stamp = check.await;
            let _ = this.update(cx, |shell, cx| {
                let Some(chrome) = &shell.chrome.view else {
                    return;
                };
                if stamp != shell.chrome.history {
                    let path = chrome.read_with(cx, |view, _| view.path.clone());
                    path.update(cx, |view, _| view.history_changed());
                }
            });
        })
        .detach();
    }

    /// The path producer takes its own reply; any other peeked answer comes back for the next peek consumer (the columns view shares the wire, ui/WindowBody.qml:232-237).
    pub(crate) fn path_answer(
        &mut self,
        side: usize,
        answer: super::Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<super::Answer> {
        if matches!(answer, super::Answer::Jumped(_)) {
            self.chrome.jumps[side] = self.chrome.jumps[side].saturating_sub(1);
        }
        let Some(chrome) = &self.chrome.view else {
            return Some(answer);
        };
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        if !path.read_with(cx, |view, _| {
            view.inputs.side == side && view.claims(&answer)
        }) {
            return Some(answer);
        }
        path.update(cx, |view, cx| view.receive(answer, window, cx));
        None
    }
}
