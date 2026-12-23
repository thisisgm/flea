//! Runtime join for the tab state, one painted strip and the window's existing pane transport.
use super::{
    bar::{Bar, Labels, Panes},
    live::{Notice, Pane},
    state::{Live, Remember, TabState},
    transfer,
};
use crate::{
    state::Shell,
    window::{
        pane::PaneHost,
        startup::{Settings, View},
    },
};
use gpui::{Bounds, Context, Entity, Pixels, Task, Window};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(crate) struct Host {
    pub tabs: [TabState; 2],
    pub bar: Bar,
    pub labels: Rc<RefCell<Labels>>,
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub capacity: Rc<Cell<bool>>,
    pub drop_zone: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub home: String,
    pub remember: Remember,
    pub menu: Option<super::context::Target>,
    pub notice: [Notice; 2],
    /// Tabs.js dropOverlay closes a side's Trash; the shell closes it once the tab action lands.
    pub trash_dropped: [bool; 2],
    pub view: Option<Entity<super::view::Strip>>,
    pub launch: transfer::Launch,
    pub timer: Option<Task<()>>,
    pub native: Option<Task<()>>,
    pub router: Option<crate::g2::drag_drop::router::Registration>,
    pub drag_serial: u64,
    pub landing_request: [Option<usize>; 2],
    pub snapshot: Option<super::atomic::Snapshot>,
    pub catchers: super::catcher::Catchers,
    pub geometry: transfer::Geometry,
    pub frames: Rc<RefCell<super::held::StripFrames>>,
    pub clients: super::geometry::Clients,
    /// Lifts that asked for the window rectangle, and the compositor client lists they asked, for tabTearoffState.
    pub lifts: usize,
    pub client_queries: usize,
    pub launch_started: bool,
    pub adopted_view: Option<&'static str>,
    pub next_view: Option<View>,
}

impl Host {
    pub fn new(settings: &Settings, path: &str) -> Self {
        Self {
            tabs: Default::default(),
            bar: Bar::new(std::process::id().to_string()),
            labels: Rc::new(RefCell::new(Labels::new(
                crate::list::Typeface::omarchy_default(),
            ))),
            capacity: Rc::new(Cell::new(true)),
            drop_zone: Rc::default(),
            bounds: Rc::default(),
            home: std::env::var("HOME").unwrap_or_default(),
            remember: Remember::seeded(&settings.data),
            menu: None,
            notice: Default::default(),
            trash_dropped: Default::default(),
            view: None,
            launch: transfer::Launch::read(|key| std::env::var(key).ok(), path),
            timer: None,
            native: None,
            router: None,
            drag_serial: 0,
            landing_request: Default::default(),
            snapshot: None,
            catchers: Default::default(),
            geometry: Default::default(),
            frames: Default::default(),
            clients: super::geometry::hyprland(),
            lifts: 0,
            client_queries: 0,
            launch_started: false,
            adopted_view: None,
            next_view: None,
        }
    }
}

struct World<'a> {
    tabs: &'a mut [TabState; 2],
    panes: &'a mut [Option<PaneHost>; 2],
    view: View,
    next_view: &'a mut Option<View>,
    settings: &'a Settings,
    home: &'a str,
    catalog: &'a flea::i18n::I18n,
    notice: &'a mut [Notice; 2],
    trash_dropped: &'a mut [bool; 2],
    adopted_view: &'a mut Option<&'static str>,
}

impl Panes for World<'_> {
    fn visit(&mut self, side: usize, f: &mut dyn FnMut(&mut TabState, &mut dyn Live)) -> bool {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return false;
        };
        f(
            &mut self.tabs[side],
            &mut Pane {
                host,
                view: self.view,
                next_view: self.next_view,
                settings: self.settings,
                home: self.home,
                catalog: self.catalog,
                notice: &mut self.notice[side],
                trash_dropped: &mut self.trash_dropped[side],
                adopted_view: self.adopted_view,
            },
        );
        true
    }
}

impl Shell {
    pub(crate) fn stop_tabs(&mut self) {
        self.strip.timer = None;
        self.strip.native = None;
        self.strip.router = None;
        self.strip.frames.borrow_mut().close();
        self.strip.capacity.set(false);
        self.strip.drop_zone.set(None);
        self.strip.geometry.cancel();
        self.strip.bar = Bar::new(std::process::id().to_string());
    }

    pub(crate) fn active_tab_identity(&self, side: usize) -> Option<u64> {
        let tabs = self.strip.tabs[side].tabs.as_ref()?;
        tabs.items.get(tabs.index).map(|tab| tab.identity)
    }

    pub(crate) fn with_tabs<R>(&mut self, f: impl FnOnce(&mut Bar, &mut dyn Panes) -> R) -> R {
        let active = [self.active_tab_identity(0), self.active_tab_identity(1)];
        let strip = &mut self.strip;
        // Only the action this call runs may close a Trash; a flag no tabs_changed consumed is stale.
        strip.trash_dropped = Default::default();
        let mut world = World {
            tabs: &mut strip.tabs,
            panes: &mut self.panes,
            view: self.view,
            next_view: &mut strip.next_view,
            settings: &self.launch.settings,
            home: &strip.home,
            catalog: &self.locale.catalog,
            notice: &mut strip.notice,
            trash_dropped: &mut strip.trash_dropped,
            adopted_view: &mut strip.adopted_view,
        };
        strip.bar.set_pane(&mut world, Some(self.focus_side));
        let value = f(&mut strip.bar, &mut world);
        for (side, previous) in active.into_iter().enumerate() {
            let tab = self.active_tab_identity(side);
            if let Some(host) = &mut self.panes[side] {
                if tab != previous {
                    host.cancel_pending_input();
                }
                host.input.owner_tab = tab;
            }
            if tab != previous {
                self.user_keys.goto.cancel_side(side);
                if let Some(join) = &self.rail {
                    join.ranks.leave_tab(side);
                }
            }
        }
        self.bind_tab_landings();
        value
    }

    /// Row and rail owners use this after validating their directory target; it uses the same tab model as t.
    pub fn open_tab(
        &mut self,
        side: usize,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if side >= 2 {
            return;
        }
        self.with_tabs(|_, panes| {
            panes.visit(side, &mut |tabs, pane| {
                tabs.open_new(pane, Some(path.clone()))
            });
        });
        self.tabs_changed(window, cx);
    }

    pub(crate) fn tab_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = self.focus_side;
        let taken = self.with_tabs(|_, panes| {
            let mut taken = false;
            panes.visit(side, &mut |tabs, pane| taken = tabs.act(action, pane));
            taken
        });
        if taken {
            self.tabs_changed(window, cx);
        }
        taken
    }

    pub(crate) fn tabs_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_tab_overlays(window, cx);
        for side in 0..2 {
            if std::mem::take(&mut self.strip.trash_dropped[side]) {
                self.drop_trash(side, window, cx);
            }
        }
        self.resolve_held_tab();
        if !self.strip.bar.out_active {
            self.strip.catchers.close(cx);
        }
        if self.strip.bar.drag_from.is_none() && !self.strip.bar.out_active {
            self.strip.geometry.cancel();
        }
        for side in 0..2 {
            self.run_navigation(side, window, cx);
        }
        self.remember_tabs();
        self.adopt_tab_view(window, cx);
        self.tab_timer(window, cx);
        self.publish_tab_notices(cx);
        cx.notify();
    }

    // Tabs.js sayCount: a verdict is a footer notice, and a count change withdraws the one standing.
    pub(crate) fn publish_tab_notices(&mut self, cx: &mut Context<Self>) {
        for side in 0..2 {
            let notice = &mut self.strip.notice[side];
            let withdraw = std::mem::take(&mut notice.withdraw)
                .then(|| notice.shown.take())
                .flatten();
            let owed = notice.owed.take();
            if withdraw.is_none() && owed.is_none() {
                continue;
            }
            let shown = self.status_messages(cx, |messages, now| {
                if let Some(serial) = withdraw {
                    messages.withdraw(serial, now);
                }
                owed.map(|text| {
                    messages.say(
                        &text,
                        false,
                        "",
                        flea::ui_logic_status_feedback::status::Hint::None,
                        now,
                    );
                    messages.notice_serial()
                })
            });
            if shown.is_some() {
                self.strip.notice[side].shown = shown;
            }
        }
    }

    pub(crate) fn remember_tabs(&mut self) {
        let side = self.focus_side;
        let mut saved = None;
        self.with_tabs(|_, panes| {
            panes.visit(side, &mut |tabs, pane| {
                saved = Some((pane.path(), tabs.remembered(pane), pane.busy()))
            });
        });
        let Some((path, plan, busy)) = saved else {
            return;
        };
        if let Some(patch) = self
            .strip
            .remember
            .owed(&path, &plan, self.view == View::Dual, busy)
            && let Some(host) = &mut self.panes[side]
        {
            host.nav
                .persist(patch, self.locale.catalog.tr("navigation.save_failed"));
        }
    }
}

#[path = "host_landing.rs"]
mod landing;
