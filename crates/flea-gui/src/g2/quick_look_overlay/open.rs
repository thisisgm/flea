//! Opens or replaces the shown subject and arms the existing reveal.
use super::*;

impl QuickLook {
    /// Opens on a subject; revealed is false while the swap still holds the card back.
    pub fn open(&mut self, subject: Subject, revealed: bool, cx: &mut Context<Self>) {
        self.open_with_plugin_page(subject, revealed, None, cx);
    }

    pub(crate) fn open_with_plugin_page(
        &mut self,
        subject: Subject,
        revealed: bool,
        page: Option<PluginPage>,
        cx: &mut Context<Self>,
    ) {
        let focus = self.plugin_pager().and(self.focused);
        self.backdrop.cancel_pill();
        self.cancel_prefetch();
        self.chrome_generation = self.chrome_generation.wrapping_add(1);
        self.close_chip_generation = self.close_chip_generation.wrapping_add(1);
        // A move from a shown card stays shown; the old card draws until the new subject reveals.
        let moving = self.held.is_some()
            || self.subject.is_some() && self.revealed && self.content_ready(cx);
        // A view drawn twice in one frame is not held: the same mounted view simply redraws.
        let same_view = self
            .subject
            .as_ref()
            .and_then(|old| old.body.doc())
            .zip(subject.body.doc())
            .is_some_and(|(old, new)| old.id() == new.id());
        self.kept_shown = moving && same_view;
        let card_drawn = !revealed && self.waiting_drawn(cx);
        if moving && !revealed && self.held.is_none() && !same_view {
            self.hold_card(cx);
        }
        let now = self.observation_time(cx);
        self.observations.borrow_mut().opened(now, revealed);
        // A held subject is gone from here; its view closes when the hold lets go.
        let next_uses_code = subject.body.doc().is_some_and(doc::Doc::uses_code);
        let moved = self
            .subject
            .as_ref()
            .and_then(|s| s.body.doc())
            .filter(|old| subject.body.doc().is_none_or(|new| new.id() != old.id()));
        if let Some(old) = moved.cloned() {
            old.close_with(!next_uses_code, cx);
        }
        self.doc_watch = subject.body.doc().map(|doc| doc.observe(cx));
        self.trace = crate::preview_trace::Trace::begin("look", &subject.name);
        self.subject = Some(subject);
        self.plugin_page = page;
        self.clear_plugin_turn_failure();
        self.plugin_bar_min = 0.;
        self.sync_expanded(cx);
        // Let go only after the new subject is in place, so a held view it reuses stays open.
        if !moving || revealed || same_view {
            self.release_held(cx);
        }
        self.strip_hide_task = None;
        self.strip_shown = false;
        self.reveal_strip(cx);
        self.arm_waiting(card_drawn, cx);
        self.retire_svg(cx);
        self.zoom = 1.;
        self.pinch = None;
        self.revealed = revealed;
        self.focused = self.plugin_focus(focus);
        self.hovered = None;
        self.pressed = None;
        self.chrome_armed = false;
        self.scroll = Scroll::default();
        self.diff_widths = viewport::DiffWidths::default();
        self.reopen_raster(cx);
        cx.notify();
    }
}
