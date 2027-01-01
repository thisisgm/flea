//! Compose the accepted U08 producer with this window's existing state and focus owners.
use super::*;

/// Builds the producer from Settings.data and the host over it; the host is the only lazy owner.
pub fn mount(catalog: Arc<I18n>, state: &Json, side: usize, cx: &mut Context<Shell>) -> Join {
    #[cfg(not(test))]
    let (runner, seed) = (
        Rc::new(crate::g2::device_rail::process::ThreadRunner),
        crate::g2::device_rail::source::seed::take(),
    );
    #[cfg(not(test))]
    let hostname = seed.as_ref().map(|seed| seed.hostname.clone());
    #[cfg(test)]
    let ((runner, hostname, _), seed) =
        (crate::g2::device_rail::source::fixture::services(cx), None);
    mount_with_source(catalog, state, side, runner, hostname, seed, cx)
}

pub(crate) fn mount_with_source(
    catalog: Arc<I18n>,
    state: &Json,
    side: usize,
    runner: Rc<dyn Runner>,
    hostname: Option<String>,
    seed: Option<crate::g2::device_rail::source::seed::Seed>,
    cx: &mut Context<Shell>,
) -> Join {
    let places = state.get("places").unwrap_or(&Json::Null);
    let mode = Mode::from_places(places);
    let width = geometry::width_stop(places.get("sidebarWidth").and_then(Json::as_f64));
    let producer = cx.new(|cx| {
        Producer::new(
            Arc::clone(&catalog),
            state,
            crate::window::startup::binary(),
            cx,
        )
    });
    let a11y_owner = cx.entity().downgrade();
    producer.update(cx, |producer, cx| {
        producer.polling = mode == Mode::Docked;
        producer.side = side;
        producer.a11y_owner = Some(a11y_owner);
        #[cfg(not(test))]
        producer.places.update(cx, |places, _| {
            places.store = flea::uistore::Store::user().ok()
        });
        #[cfg(test)]
        let _ = cx;
    });
    let observe = cx.observe(&producer, |shell, producer, cx| {
        let shown = shell
            .rail
            .as_ref()
            .is_some_and(|join| join.host.read(cx).rail.shown());
        let pending = shell.rail.as_ref().is_some_and(|join| {
            let producer = producer.read(cx);
            producer.model.borrow().add_presses != join.add_seen || producer.has_events()
        });
        if pending && let Some(join) = &mut shell.rail {
            join.places_dirty = true;
        }
        if shown || pending {
            cx.notify();
        }
    });
    let chosen = cx.subscribe(&producer, |shell, _, chosen: &PlaceChosen, _| {
        shell.place_chosen(chosen.side, chosen.recent)
    });
    let device_runner = runner.clone();
    let devices = cx.new(|_| {
        let mut source = Source::new(runner, hostname, state);
        // Only a rail drawn at launch takes it: a hidden one lists fresh when it is revealed.
        if let Some(seed) = seed.filter(|_| mode == Mode::Docked) {
            source.seed(seed);
        }
        source
    });
    let device_observe = cx.observe(&devices, |shell, devices, cx| {
        shell.rail_tail(cx);
        shell.unlock_rail_changed(cx);
        let releasing = devices.read(cx).devices.releasing();
        let wants_release = shell
            .rail
            .as_ref()
            .is_some_and(|join| join.host.read(cx).rail.wants().releasing != releasing);
        let pending = devices.read(cx).has_events() || wants_release;
        if pending && let Some(join) = &mut shell.rail {
            join.devices_dirty = true;
        }
        if pending {
            cx.notify();
        }
    });
    devices.update(cx, |source, cx| {
        source.set_polling(mode == Mode::Docked, cx)
    });
    let built = producer.clone();
    let host = cx.new(|cx| {
        Host::new(
            mode,
            width,
            Box::new(move |_, _| AnyView::from(built.clone())),
            cx,
        )
    });
    let host_subscription = cx.subscribe(&host, |shell, _, event, cx| {
        shell.rail_host(*event, cx);
    });
    let owner = cx.entity();
    let trash_subscription = cx.subscribe(
        &owner,
        |shell, _, event: &crate::g2::trash_browser::join::TrashEvent, cx| match event {
            crate::g2::trash_browser::join::TrashEvent::Count(count) => {
                shell.rail_trash_count(*count as u64, cx);
            }
        },
    );
    let ranks = producer.read(cx).ranks.clone();
    Join {
        host,
        places: producer,
        devices,
        _devices: device_observe,
        _observe: observe,
        _chosen: chosen,
        _host: host_subscription,
        focus_pending: None,
        focus_on_open: None,
        focus_choice: Choice::default(),
        ranks,
        _trash: trash_subscription,
        network: None,
        network_seed: None,
        network_runner: crate::window::network::default_runner(),
        unlock: None,
        device_runner,
        add_seen: 0,
        places_dirty: false,
        devices_dirty: false,
    }
}

impl Shell {
    /// Syncs rail mode before `route_rail` and returns `(route_devices, route_places)`, skipping hidden reads.
    pub(super) fn take_rail_routes(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (bool, bool) {
        let mode = self.launch.settings.rail_mode(
            self.rail_window_width(window),
            self.view,
            self.dual_min(),
        );
        let Some(host) = self.rail.as_ref().map(|join| join.host.clone()) else {
            return (false, false);
        };
        if host.read(cx).rail.mode() != mode {
            host.update(cx, |host, cx| host.set_mode(mode, cx));
            self.refresh_shared_slots();
            if !host.read(cx).rail.shown() {
                cx.notify();
            }
        }
        let shown = host.read(cx).rail.shown();
        let Some(join) = self.rail.as_mut() else {
            return (false, false);
        };
        let devices = std::mem::take(&mut join.devices_dirty) || shown;
        let places = std::mem::take(&mut join.places_dirty) || shown;
        (devices, places)
    }
}

impl Shell {
    pub(crate) fn rail_locale(&mut self, catalog: &Arc<I18n>, cx: &mut Context<Self>) {
        if let Some(join) = &self.rail {
            join.places.update(cx, |producer, cx| {
                producer.set_locale(Arc::clone(catalog), cx);
            });
        }
    }

    /// The same mount is called by production construction and the mounted regression fixture.
    pub(crate) fn mount_rail(&mut self, cx: &mut Context<Self>) {
        if self.rail.is_some() {
            return;
        }
        let join = mount(
            Arc::clone(&self.locale.catalog),
            &self.launch.settings.data,
            self.focus_side,
            cx,
        );
        join.places.read(cx).model.borrow_mut().cover = self.settings.cover.clone();
        self.slots.rail = Some(AnyView::from(join.host.clone()));
        self.rail = Some(join);
        self.receive_rail_drops(cx);
    }

    pub(crate) fn sync_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(join) = &self.rail else {
            return;
        };
        let mode = self.launch.settings.rail_mode(
            self.rail_window_width(window),
            self.view,
            self.dual_min(),
        );
        if mode != Mode::Docked {
            self.launch.settings.rail_pinned = false;
        }
        crate::window::glass::rail_overlay(window, mode == Mode::Overlay, cx);
        let mut shared = false;
        if join.host.read(cx).rail.mode() != mode {
            join.host.update(cx, |host, cx| host.set_mode(mode, cx));
            shared = true;
        }
        if mode == Mode::Hidden {
            self.input.remove("rail");
            if self.dual_focus.rail.contains_focused(window, cx) {
                window.focus(&self.overlay_return_focus(cx), cx);
                self.keyboard.context = flea::keys::Context::Listing;
            }
            if shared {
                self.refresh_shared_slots();
            }
            return;
        }
        self.input.register(crate::input::focus::Stop {
            name: "rail",
            handle: self.dual_focus.rail.clone(),
            context: flea::keys::Context::Rail,
        });
        let held = self.dual_focus.rail.contains_focused(window, cx);
        let focus_blocked = self.wheel_blocked(cx) || self.quick_look_open(cx);
        let changed = join.host.read(cx).rail.wants().focus != held;
        if changed {
            join.host.update(cx, |host, cx| host.focus(held, cx));
            shared = true;
        }
        if !join.host.read(cx).rail.shown() {
            if shared {
                self.refresh_shared_slots();
            }
            return;
        }
        let face = self.active_typeface();
        let menu_open = join
            .network
            .as_ref()
            .is_some_and(|network| network.menu.borrow().opened());
        let changed = join.places.update(cx, |producer, cx| {
            producer.side = self.focus_side;
            let mut model = producer.model.borrow_mut();
            let changed = model.focused != held
                || model.focus_blocked != focus_blocked
                || model.menu_open != menu_open
                || producer.typeface != face;
            model.focused = held;
            model.focus_blocked = focus_blocked;
            model.menu_open = menu_open;
            model.corner = self.corner;
            drop(model);
            if !held {
                producer.cancel_rename(cx);
            }
            if changed {
                producer.typeface = face;
                cx.notify();
            }
            changed
        });
        if shared || changed {
            self.refresh_shared_slots();
        }
    }
}

#[cfg(test)]
#[path = "rail_compose_tests.rs"]
mod tests;
