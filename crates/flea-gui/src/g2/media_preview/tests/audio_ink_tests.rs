use crate::{
    g2::media_preview::{
        ink::MediaInk,
        surface::Facts,
        view::{MediaElement, Picture},
    },
    list::bench::bench_typeface,
    palette::{hidden_name_ink, Theme},
};
use gpui::{div, prelude::*, px, size, Context, Hsla, TestAppContext, TextStyle, Window};
use std::cell::RefCell;

thread_local! {
    static INKS: RefCell<Option<Vec<Hsla>>> = const { RefCell::new(None) };
}

pub(in crate::g2::media_preview) fn record(ink: Hsla) {
    INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push(ink);
        }
    });
}

struct Audio {
    hidden: bool,
    ink: MediaInk,
}

impl Render for Audio {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(MediaElement {
            picture: Picture::Audio {
                hidden: self.hidden,
                name: "tone.ogg".into(),
                facts: "Ogg audio".into(),
            },
            reserve: 0.,
            ink: self.ink,
            typeface: bench_typeface(),
            cache: Default::default(),
            painted: Default::default(),
        })
    }
}

#[gpui::test]
fn audio_preview_shades_the_hidden_title_and_keeps_the_facts_muted(cx: &mut TestAppContext) {
    let theme = Theme::from_text("background='#1c120d'\ndark_background='#150d0a'");
    let ink = MediaInk::inherited(&TextStyle::default(), theme);
    let quiet = hidden_name_ink(ink.muted, ink.surface);
    assert_ne!(quiet, ink.foreground);
    let window = cx.open_window(size(px(902.), px(574.)), |_, _| Audio {
        hidden: false,
        ink,
    });
    for (hidden, title) in [(false, ink.foreground), (true, quiet)] {
        window
            .update(cx, |audio, _, cx| {
                audio.hidden = hidden;
                cx.notify();
            })
            .unwrap();
        let inks = cx
            .update_window(window.into(), |_, window, cx| {
                window.refresh();
                INKS.with_borrow_mut(|inks| *inks = Some(Vec::new()));
                window.draw(cx).clear(cx);
                INKS.with_borrow_mut(|inks| inks.take().unwrap())
            })
            .unwrap();
        assert_eq!(inks, [title, ink.muted]);
    }
}

#[test]
fn facts_of_row_carries_rule_hidden_for_non_dot_audio_names() {
    let catalog = crate::test_catalogs::english();
    let plain = flea::protocol::RowFacts {
        name: "tone.ogg".into(),
        ..Default::default()
    };
    let hidden = flea::protocol::RowFacts {
        rule_hidden: true,
        ..plain.clone()
    };
    assert!(!Facts::of_row(&plain, &catalog).hidden_name);
    assert!(Facts::of_row(&hidden, &catalog).hidden_name);
}
