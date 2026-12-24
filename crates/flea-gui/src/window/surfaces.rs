//! Pane state surfaces: the empty hero and the state message mount in a pane's state slot, built on first need.
use super::startup::View;
use crate::{
    g2::status_feedback::{
        hero::EmptyHero,
        state::{Facts, StateMessage, GRID, LIST},
    },
    pane::states::Kind,
    state::Shell,
};
use gpui::{AnyView, AppContext, Context, Entity};

mod read_error;

/// A listing the backend refused, kept raw so its sentence translates again when the language changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub operation: String,
    pub message: String,
    pub mode: u32,
}

/// One pane's state surfaces, built the first time its pane shows the matching state and kept after.
#[derive(Default)]
pub(crate) struct Surfaces {
    pub(crate) footer: Option<Entity<super::status::Footer>>,
    pub(crate) footer_watch: Option<gpui::Subscription>,
    pub(crate) notice_watch: Option<gpui::Subscription>,
    pub(crate) detail_height: f32,
    pub(super) detail_layout: super::status::DetailLayout,
    pub(crate) detail_text: gpui::SharedString,
    pub(crate) filesystem: super::status::Filesystem,
    pub(crate) hero: Option<Entity<EmptyHero>>,
    notice: Option<Entity<StateMessage>>,
    pub(super) reload_watch: Option<gpui::Subscription>,
    refusal: Option<Refusal>,
    scan_error: Option<u64>,
    /// A catalog key that names the refusal instead of its own sentence: a rename the dead backend may not have finished.
    said: Option<&'static str>,
    shown: Option<(Kind, View, u64)>,
}

impl Surfaces {
    pub(super) fn invalidate_state(&mut self) {
        self.shown = None;
    }

    pub(super) fn garbled_swap(&self) -> bool {
        self.refusal
            .as_ref()
            .is_some_and(|refusal| refusal.operation == "parse-swap")
    }

    /// The last failure was the backend's own end, not a folder it refused.
    pub(crate) fn backend_lost(&self) -> bool {
        self.refusal
            .as_ref()
            .is_some_and(|refusal| refusal.operation == "backend")
    }

    pub(super) fn notice(&self) -> Option<&Entity<StateMessage>> {
        self.notice.as_ref()
    }
    pub(crate) fn restyle(&self, face: &crate::list::Typeface, cx: &mut Context<Shell>) {
        if let Some(hero) = &self.hero {
            hero.update(cx, |hero, cx| {
                hero.set_typeface(face.clone(), cx);
                cx.notify();
            });
        }
        if let Some(notice) = &self.notice {
            notice.update(cx, |notice, cx| {
                notice.set_typeface(face.clone(), cx);
                cx.notify();
            });
        }
    }
    /// PaneStates' two layers as the last sync mounted them: the empty hero shown, and a state message with facts.
    pub(crate) fn layers(&self, cx: &gpui::App) -> (bool, bool) {
        let kind = self.shown.map(|(kind, _, _)| kind);
        let empty = kind == Some(Kind::Empty)
            && self
                .hero
                .as_ref()
                .is_some_and(|hero| hero.read(cx).rotation().visible());
        let message = matches!(kind, Some(Kind::Locked | Kind::Error | Kind::Waiting))
            && self
                .notice
                .as_ref()
                .is_some_and(|notice| notice.read(cx).facts().is_some());
        (empty, message)
    }

    /// A refused listing lands its message; the next sync redraws the state even when the kind stays put.
    pub(crate) fn refuse(&mut self, refusal: Refusal) {
        self.refusal = Some(refusal);
        self.scan_error = None;
        self.said = None;
        self.invalidate_state();
    }

    /// PaneWire.qml onFailed: a sentence that replaces the refusal's own, in the state slot and as its state message.
    pub(crate) fn refuse_saying(&mut self, refusal: Refusal, said: &'static str) {
        self.refuse(refusal);
        self.said = Some(said);
    }

    /// The failed pane's state sentence, as its state slot draws it.
    pub(crate) fn refused(&self, catalog: &flea::i18n::I18n) -> Option<Facts> {
        let refusal = self.refusal.as_ref()?;
        let mut facts = Facts::failed(
            if self.garbled_swap() {
                "parse"
            } else {
                &refusal.operation
            },
            &refusal.message,
            refusal.mode,
            catalog,
        );
        if let Some(said) = self.said {
            facts.sentence = catalog.tr(said).into();
        }
        Some(facts)
    }
}

impl Shell {
    /// Cuts a side's hero away and unmounts its state surface.
    fn drop_surfaces(&mut self, side: usize, cx: &mut Context<Self>) {
        let surfaces = &mut self.surfaces[side];
        if let Some(hero) = &surfaces.hero
            && hero.read(cx).rotation().visible()
        {
            hero.update(cx, |hero, cx| {
                hero.set_hint(gpui::SharedString::default(), cx);
                hero.hide(cx);
            });
        }
        surfaces.shown = None;
        self.slots.states[side] = None;
    }

    fn new_folder_key(&self) -> Option<String> {
        use flea::keys::presentation::{row_for, spelled};

        if self
            .launch
            .settings
            .data
            .get("keyHints")
            .and_then(flea::jsondoc::Json::as_bool)
            != Some(true)
        {
            return None;
        }
        let preset = self.key_preset();
        let facts = &self.user_keys.facts;
        let bindings = &facts.keys.bindings;
        if bindings.is_empty() {
            return row_for(preset, "newFolder", None).map(|row| spelled(row.keys));
        }
        let verdicts = facts.current_verdicts(preset)?;
        if let Some((binding, _)) = bindings
            .iter()
            .zip(verdicts)
            .find(|(binding, verdict)| binding.action == "newFolder" && verdict.answers())
        {
            return Some(spelled(&binding.keys()));
        }
        let row = row_for(preset, "newFolder", None)?;
        let declares = |id: &str| facts.declares(id);
        facts
            .keys
            .find_override(preset, row.input(), row.action, &declares, verdicts)
            .is_none()
            .then(|| spelled(row.keys))
    }

    fn empty_help(
        &self,
        side: usize,
        host: &super::pane::PaneHost,
        cx: &gpui::App,
    ) -> gpui::SharedString {
        let pane = &host.pane;
        if side != self.focus_side
            || self.keyboard.context != flea::keys::Context::Listing
            || host.stopped
            || pane.held.total != 0
            || pane.swap.pending.is_some()
            || pane.swap.session.open()
            || pane.state.search
            || !pane.state.query.is_empty()
            || host.search.owner.active()
            || host.search.owner.session.running
            || host.search.owner.session.leaving
            || host.filter.owner.up()
            || host.filter.shown.is_some()
            || host.recent.on
            || (self.trash.as_ref().is_some_and(|trash| trash.side == side)
                && self.trash_opened(cx))
            || !host.path.starts_with('/')
            || pane.path() != host.path
            || !host.sizes.local_folder(&host.path)
            || !host
                .backend
                .as_ref()
                .is_some_and(|backend| backend.listed_writable(&host.path))
            || self.transfer_where(&|_| true).is_some()
            || (0..2).any(|side| {
                self.operation_view(side)
                    .is_some_and(|view| view.read(cx).model.wire.transfer.running)
            })
        {
            return gpui::SharedString::default();
        }
        let catalog = &self.locale.catalog;
        self.new_folder_key()
            .map_or_else(gpui::SharedString::default, |key| {
                catalog
                    .tr_args("pane.empty.hint_new_folder", &[&catalog.keycap(&key)])
                    .into()
            })
    }

    /// Mounts or drops one pane's state surface to match its state; a pane that shows no state builds nothing.
    pub(crate) fn sync_surfaces(&mut self, side: usize, cx: &mut Context<Self>) {
        // The pane the renderer draws on this side, so a pane left out of the frame keeps no caption running.
        if self.shown_pane(side).is_none() {
            self.drop_surfaces(side, cx);
            return;
        }
        let Some(host) = &self.panes[side] else {
            return;
        };
        // A live search with a non-empty query that holds no rows is never an empty folder; erasing the query restores EmptyHero.
        if host.pane.state.search
            && !host.pane.state.query.is_empty()
            && host.pane.held.total == 0
            && matches!(host.pane.state.kind, Kind::Empty | Kind::Ready)
        {
            self.drop_surfaces(side, cx);
            return;
        }
        let kind = host.pane.state.kind;
        let key = (kind, self.view, self.locale.revision);
        // Focus, permissions and bindings can change while the same hero stays mounted.
        let help = if kind == Kind::Empty {
            self.empty_help(side, host, cx)
        } else {
            gpui::SharedString::default()
        };
        if let Some(hero) = self.surfaces[side].hero.clone() {
            hero.update(cx, |hero, cx| hero.set_hint(help.clone(), cx));
        }
        if self.surfaces[side].shown == Some(key) {
            return;
        }
        let catalog = self.locale.catalog.clone();
        let facts = match kind {
            Kind::Waiting => Some(Facts::waiting(&catalog)),
            Kind::Locked => self.surfaces[side].refused(&catalog),
            Kind::Error => self.read_error(side, &host.pane.state.target).or_else(|| {
                self.surfaces[side].scan_error = None;
                self.surfaces[side].refused(&catalog)
            }),
            _ => None,
        };
        let surfaces = &mut self.surfaces[side];
        let entered = surfaces.shown.map(|(previous, _, _)| previous) != Some(kind);
        surfaces.shown = Some(key);
        if !matches!(kind, Kind::Locked | Kind::Error) {
            surfaces.refusal = None;
            surfaces.scan_error = None;
            surfaces.said = None;
        }
        let typeface = host.list.borrow().typeface.clone();
        let metrics = if self.view == View::Grid && kind != Kind::Waiting {
            GRID
        } else {
            LIST
        };
        let mut view: Option<AnyView> = None;
        if kind == Kind::Empty {
            let hero = surfaces
                .hero
                .get_or_insert_with(|| {
                    cx.new(|cx| {
                        let mut hero = EmptyHero::new(&catalog, cx);
                        hero.set_overlaid();
                        hero
                    })
                })
                .clone();
            hero.update(cx, |hero, cx| {
                hero.set_typeface(typeface.clone(), cx);
                hero.translated(&catalog);
                hero.set_hint(help, cx);
                if entered {
                    hero.show(true, cx);
                }
            });
            view = Some(hero.into());
        } else if let Some(hero) = surfaces.hero.as_ref()
            && entered
        {
            hero.update(cx, |hero, cx| hero.hide(cx));
        }
        if let Some(mut facts) = facts {
            if kind == Kind::Error && (host.stopped || surfaces.garbled_swap()) {
                facts.reload = Some(catalog.tr("keys.action.reload").into());
            }
            let notice = surfaces
                .notice
                .get_or_insert_with(|| cx.new(|_| StateMessage::new()))
                .clone();
            notice.update(cx, |notice, cx| {
                notice.set_typeface(typeface.clone(), cx);
                notice.set_metrics(metrics, cx);
                notice.set(Some(facts), cx);
            });
            view = Some(notice.into());
        } else if let Some(notice) = surfaces.notice.as_ref() {
            notice.update(cx, |notice, cx| notice.set(None, cx));
        }
        self.slots.states[side] = view;
    }
}

#[cfg(test)]
impl Surfaces {
    /// Entities built so far; a window that has not shown a state builds none.
    pub(crate) fn built(&self) -> usize {
        usize::from(self.hero.is_some()) + usize::from(self.notice.is_some())
    }
    /// The facts the mounted message draws, if it draws any.
    pub(crate) fn facts(&self, cx: &impl AppContext) -> Option<Facts> {
        self.notice
            .as_ref()
            .and_then(|notice| notice.read_with(cx, |notice, _| notice.facts().cloned()))
    }
}
