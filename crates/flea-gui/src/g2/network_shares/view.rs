//! The network card entity; the shell consumes its typed worker, persistence and focus effects.
use super::{
    dialog::{Dialog, Effect, Focus},
    drawing::Drawn,
    words::Words,
};
use crate::g2::file_ops::palette::CardPalette;
use flea::i18n::I18n;
use gpui::{Context, EventEmitter, FocusHandle, Window};
use std::{cell::RefCell, sync::Arc};

pub struct NetworkEvent(pub Effect);
pub struct NetworkView {
    eye_timeout: Option<gpui::Task<()>>,
    pub(super) activation: Option<gpui::Subscription>,
    pub model: Dialog,
    pub palette: CardPalette,
    pub cards_below: usize,
    pub(crate) catalog: Arc<I18n>,
    pub(crate) words: Words,
    pub(crate) drawn: RefCell<Drawn>,
    pub(crate) revision: u64,
    pub hovered: Option<Focus>,
    pub pressed: Option<Focus>,
    pub(super) selecting: Option<usize>,
    pub scroll: f32,
    /// The wheel or the thumb placed the scroll, so it may rest inside a row.
    pub(super) hand_scrolled: bool,
    pub(super) scale: f32,
    pub(super) focus: FocusHandle,
    pub input: crate::path::entry::Entry,
    pub(super) input_owner: Option<Focus>,
    pub(super) password_selection: std::ops::Range<usize>,
    pub(super) password_reversed: bool,
    pub(super) password_marked: Option<std::ops::Range<usize>>,
    pub(super) shown_status: Option<(&'static str, String)>,
    pub(super) dimensions: (f32, f32),
}

impl EventEmitter<NetworkEvent> for NetworkView {}
impl NetworkView {
    pub fn new(catalog: Arc<I18n>, palette: CardPalette, cx: &mut Context<Self>) -> Self {
        Self {
            activation: None,
            words: Words::new(&catalog),
            catalog,
            palette,
            cards_below: 0,
            model: Dialog::default(),
            drawn: RefCell::default(),
            revision: 1,
            hovered: None,
            pressed: None,
            selecting: None,
            scroll: 0.,
            hand_scrolled: false,
            scale: 1.,
            focus: cx.focus_handle(),
            input: Default::default(),
            input_owner: None,
            password_selection: 0..0,
            password_reversed: false,
            password_marked: None,
            eye_timeout: None,
            shown_status: None,
            dimensions: (0., 0.),
        }
    }
    pub(crate) fn restore_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.opened {
            window.focus(&self.focus, cx);
        }
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.opened || self.model.busy() {
            return;
        }
        self.model.open();
        self.scroll = 0.;
        self.load_input();
        self.changed(cx);
        window.focus(&self.focus, cx);
    }
    /// Add a Network Share opened from a nearby host: the card at rest, then that host's fields filled.
    pub fn open_suggested(
        &mut self,
        origin: u64,
        address: &flea::ui_logic_network_shares::networkaddress::Address,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_for(origin, window, cx);
        window.focus(&self.focus, cx);
        self.model.suggest(address);
        self.load_input();
        self.changed(cx);
    }
    pub(crate) fn visible(&self) -> bool {
        self.model.opened
    }
    pub fn open_for(&mut self, origin: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.opened || self.model.busy() {
            return;
        }
        self.model.origin = origin;
        self.open(window, cx);
    }
    pub fn mount_finished(
        &mut self,
        id: u64,
        uri: &str,
        result: Result<(), &'static str>,
        connect_failed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.model.opened
            || !self.model.connecting
            || self.model.request != id
            || self.model.pending_uri != uri
        {
            return;
        }
        let effects = self.model.mount_finished(id, uri, result, connect_failed);
        self.load_input();
        self.effects(effects, cx);
    }
    pub fn saved(&mut self, id: u64, success: bool, detail: &str, cx: &mut Context<Self>) {
        if !self.model.opened || !self.model.saving || self.model.request != id {
            return;
        }
        let effects = self.model.saved(id, success, detail);
        self.load_input();
        self.effects(effects, cx);
    }
    pub fn backend_died(&mut self, cx: &mut Context<Self>) {
        let effects = self.model.backend_died();
        self.load_input();
        self.effects(effects, cx);
    }
    pub fn set_catalog(&mut self, catalog: Arc<I18n>, cx: &mut Context<Self>) {
        self.words = Words::new(&catalog);
        self.catalog = catalog;
        self.changed(cx);
    }
    pub fn set_palette(&mut self, palette: CardPalette, cx: &mut Context<Self>) {
        self.palette = palette;
        self.changed(cx);
    }
    pub fn effects(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            cx.emit(NetworkEvent(effect));
        }
        self.changed(cx);
    }
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        let status = self
            .model
            .status
            .map(|key| (key, self.model.detail.clone()));
        let limit = self.scroll_limit(self.body_height(self.dimensions.1));
        if status != self.shown_status || self.scroll > limit {
            self.fit_focus();
            self.shown_status = status;
        }
        self.revision += 1;
        cx.notify();
    }
    pub(super) fn paint_changed(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        cx.notify();
    }

    pub fn reveal_held(&mut self, held: bool, cx: &mut Context<Self>) {
        self.eye_timeout = None;
        let was_revealed = self.model.reveal;
        self.model.reveal = held
            && self.model.opened
            && !self.model.busy()
            && self.model.form.protocol.credentials();
        if was_revealed && !self.model.reveal {
            let mut drawn = self.drawn.borrow_mut();
            drawn
                .text
                .retain(|text| text.field != Some(Focus::Password));
            drawn.ime = Default::default();
        }
        self.paint_changed(cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.reveal_held(false, cx);
        self.selecting = None;
        self.drawn.borrow_mut().bar = Default::default();
        let effects = self.model.close();
        if self.model.opened {
            return;
        }
        self.input.close();
        self.input_owner = None;
        self.drawn.borrow_mut().ime.registered = None;
        self.password_selection = 0..0;
        self.password_reversed = false;
        self.password_marked = None;
        self.effects(effects, cx);
    }
    pub fn load_input(&mut self) {
        self.fit_focus();
        self.input_owner = None;
        self.drawn.borrow_mut().ime.registered = None;
        self.password_marked = None;
        let units = super::secret_edit::units(&self.model.password);
        self.password_selection = units..units;
        self.password_reversed = false;
        if self.model.focus == Focus::Password
            && self.model.opened
            && !self.model.busy()
            && !self.model.committed
        {
            crate::g2::device_rail::private_entry::begin(&mut self.input, &self.model.password);
            self.input.move_to(self.input.text.len());
            self.input_owner = Some(Focus::Password);
            return;
        }
        let text = match self.model.focus {
            Focus::Label => &self.model.form.label,
            Focus::Host => &self.model.form.host,
            Focus::Port => &self.model.form.port,
            Focus::Path => &self.model.form.path,
            Focus::Domain => &self.model.form.domain,
            Focus::User => &self.model.form.user,
            _ => {
                self.input = Default::default();
                return;
            }
        };
        self.input.kind = if self.model.focus == Focus::Port {
            crate::path::entry::Kind::Digits
        } else {
            crate::path::entry::Kind::Text
        };
        self.input.begin(text);
        self.input.move_to(text.len());
        self.input_owner = Some(self.model.focus);
    }
    /// The LABEL hint names the share from committed text, never from a HOST or SHARE preedit.
    pub(super) fn derived_name(&self) -> String {
        let mut form = std::borrow::Cow::Borrowed(&self.model.form);
        if self.input.marked.is_some() {
            let committed = self.input.committed().into_owned();
            match self.input_owner {
                Some(Focus::Host) => form.to_mut().host = committed,
                Some(Focus::Path) => form.to_mut().path = committed,
                _ => {}
            }
        }
        form.name()
    }
    pub fn edited(&mut self, cx: &mut Context<Self>) {
        let target = match self.model.focus {
            Focus::Label => &mut self.model.form.label,
            Focus::Host => &mut self.model.form.host,
            Focus::Port => &mut self.model.form.port,
            Focus::Path => &mut self.model.form.path,
            Focus::Domain => &mut self.model.form.domain,
            Focus::User => &mut self.model.form.user,
            _ => return,
        };
        target.clone_from(&self.input.text);
        self.changed(cx);
    }
    pub(super) fn accessible_activate(&mut self, focus: Focus, cx: &mut Context<Self>) {
        if focus != Focus::Eye {
            self.activate(focus, cx);
            return;
        }
        if self.model.committed || !self.model.ring().contains(&focus) {
            return;
        }
        let reveal = !self.model.reveal;
        self.activate(focus, cx);
        self.reveal_held(reveal, cx);
        if self.model.reveal {
            self.eye_timeout = Some(cx.spawn(async |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let _ = view.update(cx, |view, cx| view.reveal_held(false, cx));
            }));
        }
    }

    pub(super) fn pointer_activate(&mut self, focus: Focus, cx: &mut Context<Self>) {
        let Focus::Protocol(index) = focus else {
            return self.activate(focus, cx);
        };
        if self.model.busy() || self.model.committed || index >= self.words.protocols.len() {
            return;
        }
        let previous = self.model.focus;
        if !self.model.pick(index) {
            return;
        }
        if self.model.focus != previous || previous == Focus::Port {
            self.load_input();
        }
        self.changed(cx);
    }

    pub(super) fn activate(&mut self, focus: Focus, cx: &mut Context<Self>) {
        let available = match focus {
            Focus::Protocol(index) => {
                !self.model.committed
                    && index < self.words.protocols.len()
                    && index != self.model.form.protocol as usize
            }
            _ => self.model.ring().contains(&focus),
        };
        if !available {
            return;
        }
        if self.model.busy() && focus != Focus::Cancel {
            return;
        }
        if self.model.committed && !matches!(focus, Focus::Cancel | Focus::Connect) {
            return;
        }
        self.reveal_held(false, cx);
        self.model.focus = focus;
        match focus {
            Focus::Discover => self.effects(vec![Effect::Discover(self.model.origin)], cx),
            Focus::Protocol(index) => {
                self.model.pick(index);
            }
            Focus::Cancel => return self.close(cx),
            Focus::Connect => {
                let effects = self.model.submit();
                self.effects(effects, cx);
            }
            Focus::Eye => {}
            Focus::Remember => self.model.remember = !self.model.remember,
            Focus::Tls => self.model.form.toggle_tls(),
            _ => {}
        }
        self.load_input();
        self.changed(cx);
    }
}
