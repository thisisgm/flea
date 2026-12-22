//! Close input and retire the current subject in the same update.
use super::*;

impl QuickLook {
    /// close() in Preview.qml: every per-subject flag goes, so the next open starts clean.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.take() else {
            return;
        };
        self.backdrop.cancel_pill();
        let now = self.observation_time(cx);
        self.observations.borrow_mut().closed(now);
        self.cancel_prefetch();
        self.raster_latest.fetch_add(1, Ordering::SeqCst);
        self.strip_hide_task = None;
        self.strip_shown = false;
        self.ground.reset();
        self.revealed = false;
        // Retire the held card together with the current subject.
        self.kept_shown = false;
        self.focused = None;
        self.hovered = None;
        self.pressed = None;
        self.chrome_armed = false;
        self.motion
            .sample(false, cx.background_executor().now(), cx.reduce_motion());
        self.finish_close(subject, cx);
        cx.emit(Event::Closed);
        cx.notify();
    }

    fn finish_close(&mut self, subject: Subject, cx: &mut Context<Self>) {
        self.backdrop.reset();
        self.doc_watch = None;
        if let Some(doc) = subject.body.doc().filter(|doc| self.kept != Some(doc.id())) {
            doc.close(cx);
        }
        drop(subject);
        self.ground.reset();
        self.release_held(cx);
        self.retire_svg(cx);
        self.release_closed_cache(cx);
        // A closed card's animation is not claimed again, so its decoded rest goes with it.
        super::jail::release_rests();
        self.zoom = 1.;
        self.pinch = None;
        self.revealed = false;
        self.expanded = false;
        self.strip_shown = false;
        self.waiting_due = false;
        self.waiting_hold = None;
        self.focused = None;
        self.hovered = None;
        self.pressed = None;
        self.chrome_armed = false;
        self.scroll = Scroll::default();
        Self::trim_after_close(cx);
    }

    pub(super) fn trim_after_close(cx: &mut Context<Self>) {
        // Run after the queued retirement of the card's raster.
        cx.defer(|cx| crate::heap_trim::schedule_give_back(cx.background_executor()));
    }
}

#[cfg(test)]
fn text_subject(name: &str) -> Subject {
    Subject {
        name: name.into(),
        hidden: false,
        icon: "text-plain".into(),
        mode: 0o100644,
        state: State::Text,
        shape: Shape::unknown(State::Text),
        body: Body::Text {
            lines: vec!["a preview".into()],
            count: String::new(),
        },
    }
}

#[cfg(test)]
#[gpui::test]
fn quick_look_trims_once_after_the_closing_subject_is_released(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;

    let look = cx.new(|_| QuickLook::new(std::sync::Arc::new(crate::test_catalogs::english())));
    let calls = crate::heap_trim::calls();
    look.update(cx, |look, cx| look.close(cx));
    assert_eq!(crate::heap_trim::calls(), calls);

    look.update(cx, |look, cx| {
        look.open(text_subject("notes.txt"), true, cx);
        look.close(cx);
        assert!(look.subject().is_none());
        assert!(!look.visible());
        look.close(cx);
    });
    cx.run_until_parked();
    assert_eq!(crate::heap_trim::calls(), calls + 1);
    look.update(cx, |look, cx| look.close(cx));
    assert_eq!(crate::heap_trim::calls(), calls + 1);
}

#[cfg(test)]
#[gpui::test]
fn quick_look_reopen_keeps_the_new_subject_and_trims_once(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;

    cx.update(|cx| cx.set_reduce_motion(false));
    let look = cx.new(|_| QuickLook::new(std::sync::Arc::new(crate::test_catalogs::english())));
    let calls = crate::heap_trim::calls();
    look.update(cx, |look, cx| {
        look.open(text_subject("old.txt"), true, cx);
        look.close(cx);
        assert!(!look.visible());
        assert!(look.subject().is_none());
        look.open(text_subject("new.txt"), true, cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(140));
    cx.run_until_parked();
    look.read_with(cx, |look, _| {
        assert_eq!(look.subject.as_ref().unwrap().name, "new.txt")
    });
    assert_eq!(crate::heap_trim::calls(), calls + 1);
}

#[cfg(test)]
#[gpui::test]
fn glass_p1_quick_look_lifts_an_unframed_title_only(cx: &mut gpui::TestAppContext) {
    use crate::{palette::Theme, window::glass};
    use gpui::{AppContext as _, WindowBackgroundAppearance as Appearance};

    let colors =
        "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\naccent='#81a1c1'";
    let theme = Theme {
        glass: glass::Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let inks = theme.glass.chrome_inks.expect("glass inks");
    let primary = inks[0];
    let hidden = inks[glass::HIDDEN_NAME_SLOT];
    let solid_hidden = crate::palette::hidden_name_ink(theme.muted, theme.surface);
    let lifted_fallback = crate::palette::hidden_name_ink(inks[2], theme.surface);
    assert_ne!(theme.foreground, primary);
    assert_ne!(hidden, solid_hidden);
    assert_ne!(hidden, lifted_fallback);
    let handle = cx.add_window(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    for (framed, dotfile, appearance, expected) in [
        (false, false, Appearance::Transparent, primary),
        (true, false, Appearance::Transparent, theme.foreground),
        (false, false, Appearance::Opaque, theme.foreground),
        (false, true, Appearance::Transparent, hidden),
        (true, true, Appearance::Transparent, solid_hidden),
        (false, true, Appearance::Opaque, solid_hidden),
    ] {
        let ink = handle
            .update(cx, |view, window, cx| {
                cx.set_global(theme);

                glass::mount(window, appearance, cx);
                view.set_look(Look::of_text(&window.text_style(), theme), cx);
                let mut subject = text_subject(if dotfile {
                    ".fixture.txt"
                } else {
                    "fixture.txt"
                });
                subject.hidden = dotfile;
                if !framed {
                    subject.body = Body::CannotShow {
                        sentence: "Cannot show".into(),
                        error: true,
                        controls: Vec::new(),
                    };
                }
                view.open(subject, true, cx);
                assert_eq!(view.subject().expect("subject").body.framed(cx), framed);
                std::rc::Rc::clone(&view.observations)
            })
            .expect("Quick Look window");
        for _ in 0..2 {
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("Quick Look frame");
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
        }
        assert_eq!(
            ink.borrow().title_ink,
            Some(expected),
            "framed={framed} dotfile={dotfile} {appearance:?}"
        );
    }
}
