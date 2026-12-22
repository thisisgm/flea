//! Settings > View's two empty folder rows as one window-wide value, and how a hero follows it.
use super::super::caption::{heading_for, tracking_for};
use super::super::now_ms;
use super::EmptyHero;
use flea::i18n::I18n;
use flea::jsondoc::Json;
use flea::ui_logic_status_feedback::empty::PHRASES;
use gpui::{App, Context, Global, Hsla, SharedString};

/// Show Omi in empty folders and Rotate empty folder messages; each turns on alone, and both ship off so a fresh pane never wakes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmptyLook {
    pub omi: bool,
    pub rotate: bool,
}

impl Global for EmptyLook {}

impl EmptyLook {
    #[cfg(test)]
    pub(crate) const fn with_omi() -> Self {
        Self {
            omi: true,
            rotate: true,
        }
    }

    /// Only a stored true turns either on; an absent or unreadable key stays off.
    pub fn read(data: &Json) -> Self {
        let on = |key: &str| data.get(key).and_then(Json::as_bool) == Some(true);
        Self {
            omi: on("emptyFolderOmi"),
            rotate: on("emptyFolderRotate"),
        }
    }

    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Only a change reaches the heroes' observers.
    pub fn apply(data: &Json, cx: &mut App) {
        let look = Self::read(data);
        if Self::current(cx) != look {
            cx.set_global(look);
        }
    }
}

impl EmptyHero {
    /// Phrases are translated, raised and tracked once per language (caseless scripts neither), never in render or paint.
    pub fn translated(&mut self, catalog: &I18n) {
        self.shaped = None;
        self.tracking = tracking_for(catalog.language());
        let raise = |key: &str| -> SharedString {
            heading_for(&catalog.tr(key), catalog.language()).into()
        };
        self.rotating = PHRASES.iter().map(|key| raise(key)).collect();
        self.fixed = raise("pane.empty.fixed");
        self.phrases = self.active_phrases();
    }

    pub fn look(&self) -> EmptyLook {
        self.look
    }

    /// The ink of the mark the pane shows: Omi's accent, or the still spiral's quiet frame.
    pub(crate) fn mark_ink(&self) -> Option<Hsla> {
        if self.look.omi {
            Some(self.omi.ink())
        } else {
            self.painted_ink.map(|ink| ink.muted_frame)
        }
    }

    /// The still spiral draws whole on its first frame, so only Omi has an entrance to wait for.
    pub(crate) fn mark_settled(&self) -> bool {
        !self.look.omi || self.rotation.mark_settled()
    }

    /// Unticked messages hold EMPTY FOLDER alone, so every width and every shaped beat reads one phrase.
    fn active_phrases(&self) -> Vec<SharedString> {
        if self.look.rotate {
            self.rotating.clone()
        } else {
            vec![self.fixed.clone()]
        }
    }

    pub(super) fn observe_look(&mut self, cx: &mut Context<Self>) {
        self.look_changed(EmptyLook::current(cx), cx);
        self.look_watch = Some(cx.observe_global::<EmptyLook>(|hero, cx| {
            hero.look_changed(EmptyLook::current(cx), cx);
        }));
    }

    fn look_changed(&mut self, look: EmptyLook, cx: &mut Context<Self>) {
        let held = !look.rotate;
        if self.look == look && self.rotation.held() == held {
            return;
        }
        self.look = look;
        self.timer = None;
        self.shaped = None;
        self.rotation.set_held(held, now_ms(self.base, cx));
        self.phrases = self.active_phrases();
        cx.notify();
    }
}
