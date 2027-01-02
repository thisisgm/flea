//! Close input and retire the current subject in the same update.
use super::*;

impl QuickLook {
    /// close() in Preview.qml: every per-subject flag goes, so the next open starts clean.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.take() else {
            return;
        };
        self.info = Default::default();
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
        self.plugin_page = None;
        self.clear_plugin_turn_failure();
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
        self.end_waiting();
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
    cx.advance_clock(Duration::from_millis(140));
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
                window.draw(cx);
            })
            .expect("Quick Look frame");
            cx.advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
        }
        assert_eq!(
            ink.borrow().title_ink,
            Some(expected),
            "framed={framed} dotfile={dotfile} {appearance:?}"
        );
    }
}

#[gpui::test]
fn closing_a_finished_code_quick_look_sends_one_codeclose_request(cx: &mut gpui::TestAppContext) {
    use crate::g2::doc_preview::code::{CodeHost, CodeView, Metrics, Palette, Typeface};
    use flea::ui_logic_doc_preview::code_view::{Answer, Ask, Reply};
    use gpui::{AppContext, SharedString};
    use std::{cell::RefCell, rc::Rc};

    #[derive(Clone, Default)]
    struct Spy {
        asks: Rc<RefCell<Vec<(String, Ask)>>>,
        closes: Rc<RefCell<Vec<String>>>,
    }
    impl CodeHost for Spy {
        fn ask_code(&self, slot: &str, ask: &Ask) -> u64 {
            let mut asks = self.asks.borrow_mut();
            asks.push((slot.to_owned(), ask.clone()));
            asks.len() as u64
        }
        fn close_code(&self, slot: &str) {
            self.closes.borrow_mut().push(slot.to_owned());
        }
    }

    let make_code = |spy: &Spy, path: &str, cx: &mut gpui::Context<CodeView>| {
        let ink = crate::palette::Theme::default().foreground;
        let mut view = CodeView::new(
            "look",
            Typeface {
                font: gpui::font("JetBrains Mono"),
                body: px(12.),
                caption: px(12.),
            },
            Palette {
                foreground: ink,
                muted: ink,
                muted_frame: ink,
                gutter: ink,
                inks: [ink; 7],
            },
            Metrics {
                inset: 10.,
                top: 11.,
                right: 10.,
                row: 17.,
                gap: 10.,
                state_mark: 16.,
            },
            (SharedString::from("file-text"), &[]),
        );
        view.frame = (600., 400.);
        view.set_host(Some(Box::new(spy.clone())), cx);
        view.set_subject(path, 16, false, None, cx);
        view.set_active(true, cx);
        view
    };

    let spy = Spy::default();
    let code_a = cx.new(|cx| make_code(&spy, "/tmp/alpha.rs", cx));
    assert_eq!(spy.asks.borrow().len(), 1);
    code_a.update(cx, |view, cx| {
        view.reply(
            Reply {
                token: 1,
                state: Answer::Styled,
                first: 1,
                total: 1,
                lines: vec![vec![(5, "fn".into()), (0, " a() {}".into())]],
                rev: None,
            },
            cx,
        );
        assert_eq!(view.lines.token, 0, "preview is finished, not loading");
        assert_eq!(view.lines.answer, Answer::Styled);
    });

    let look = cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let subject_of = |name: &str, path: &str, view: gpui::Entity<CodeView>| Subject {
        name: name.into(),
        hidden: false,
        icon: "file-code".into(),
        mode: 0o100644,
        state: State::Code,
        shape: Shape::unknown(State::Code),
        body: Body::Doc(doc::Doc {
            view: doc::View::Code(view),
            path: path.into(),
            page: 0,
        }),
    };
    look.update(cx, |look, cx| {
        look.open(
            subject_of("alpha.rs", "/tmp/alpha.rs", code_a.clone()),
            true,
            cx,
        );
        // Switching to another code preview must not close the slot behind the new view.
        let code_b = cx.new(|cx| make_code(&spy, "/tmp/beta.rs", cx));
        look.open(
            subject_of("beta.rs", "/tmp/beta.rs", code_b.clone()),
            true,
            cx,
        );
        code_b.update(cx, |view, cx| {
            view.reply(
                Reply {
                    token: 2,
                    state: Answer::Styled,
                    first: 1,
                    total: 1,
                    lines: vec![vec![(5, "fn".into()), (0, " b() {}".into())]],
                    rev: None,
                },
                cx,
            );
        });
        assert!(
            spy.closes.borrow().is_empty(),
            "no close request while another code view holds the slot"
        );
        // Closing the finished Quick Look emits one codeclose request and no extra code ask.
        look.close(cx);
        look.close(cx);
        assert_eq!(spy.closes.borrow().as_slice(), &["look"]);

        // Closing a pending code preview emits codeclose once to cancel the in-flight job.
        let pending = cx.new(|cx| make_code(&spy, "/tmp/pending.rs", cx));
        look.open(
            subject_of("pending.rs", "/tmp/pending.rs", pending),
            true,
            cx,
        );
        look.close(cx);
        look.close(cx);
        assert_eq!(spy.closes.borrow().as_slice(), &["look", "look"]);

        // Refused and plain code previews emit no codeclose request on close.
        for (idx, (name, state, lines)) in [
            ("bin.dat", Answer::Binary, Vec::new()),
            ("plain.txt", Answer::Plain, vec![vec![(0, "plain".into())]]),
        ]
        .into_iter()
        .enumerate()
        {
            let path = format!("/tmp/{name}");
            let view = cx.new(|cx| make_code(&spy, &path, cx));
            view.update(cx, |view, cx| {
                view.reply(
                    Reply {
                        token: (4 + idx) as u64,
                        state,
                        first: 1,
                        total: lines.len(),
                        lines,
                        rev: None,
                    },
                    cx,
                );
            });
            look.open(subject_of(name, &path, view), true, cx);
            look.close(cx);
        }
        assert_eq!(spy.closes.borrow().as_slice(), &["look", "look"]);

        // Reusing a cached CodeView for a subject that sends no ask releases the prior cache.
        let reused = cx.new(|cx| make_code(&spy, "/tmp/reused.rs", cx));
        reused.update(cx, |view, cx| {
            view.reply(
                Reply {
                    token: 6,
                    state: Answer::Styled,
                    first: 1,
                    total: 1,
                    lines: vec![vec![(5, "fn".into()), (0, " r() {}".into())]],
                    rev: None,
                },
                cx,
            );
            view.set_subject("/tmp/empty.rs", 0, true, Some(String::new()), cx);
            assert_eq!(spy.closes.borrow().as_slice(), &["look", "look", "look"]);
            view.set_active(false, cx);
        });
    });

    assert_eq!(spy.asks.borrow().len(), 6, "no spurious code asks on close");
    assert_eq!(spy.closes.borrow().as_slice(), &["look", "look", "look"]);
}
