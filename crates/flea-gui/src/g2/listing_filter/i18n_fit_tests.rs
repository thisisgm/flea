//! Every catalog's way out and pinned word leave a short query whole beside the pin and the clear button in a narrow pane, at text sizes 12 and 14.
use super::{
    buttons::ButtonSizes,
    present::{Pin, StripText},
    strip::{StripState, GAP, HEIGHT, PAD_X},
    StripView,
};
use crate::list::Typeface;
use flea::jsondoc::{self, Json};
use gpui::{font, px, size, TestAppContext};
use std::{borrow::Cow, cell::RefCell, fs, path::Path, rc::Rc};

#[test]
fn i18n_fit_filter_strip_words_beside_the_pin() {
    let platform = gpui_platform::current_platform(true).text_system();
    let mut app = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let state = Rc::new(RefCell::new(StripState::new(Typeface::omarchy_default())));
    let view = StripView {
        state: Rc::clone(&state),
        owner: None,
    };
    let (view, mut cx) = app.add_window_view(|_, _| view);
    cx.simulate_resize(size(px(320.), px(HEIGHT)));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    let mut catalogs = 0;
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path().join("flea.json");
        if !path.is_file() {
            continue;
        }
        catalogs += 1;
        let catalog = jsondoc::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let word = |key: &str| {
            let text = catalog.get(key).and_then(Json::as_str);
            text.unwrap_or_else(|| panic!("{}: no {key}", path.display()))
                .to_owned()
        };
        assert_ne!(word("filter.pin"), word("filter.unpin"), "{path:?}");
        assert_ne!(word("filter.clear"), word("filter.unpin"), "{path:?}");
        for (key, base) in ["filter.esc_clears", "filter.pinned"]
            .into_iter()
            .flat_map(|key| [(key, 12), (key, 14)])
        {
            let mut strip = state.borrow_mut();
            strip.typeface = Typeface {
                font: font("JetBrains Mono"),
                ..Typeface::omarchy_default().at_base(base)
            };
            strip.text = StripText {
                query: "holidays".into(),
                caret: true,
                way_out: word(key).into(),
                pin: Some(Pin {
                    label: word("filter.pin").into(),
                    pinned: key == "filter.pinned",
                    enabled: true,
                    clear: word("filter.clear").into(),
                }),
                ..Default::default()
            };
            let scale = strip.height() / HEIGHT;
            drop(strip);
            view.update(&mut cx, |_, cx| cx.notify());
            cx.update(|window, cx| window.draw(cx));
            let laid = state.borrow().laid.expect("drawn");
            let caret = laid.caret.expect("typing");
            let step = format!("{path:?} {key} at {base}");
            assert_eq!(
                state.borrow().query.words().map(|words| words.as_ref()),
                Some("holidays"),
                "{step}: the query is whole"
            );
            assert!(
                caret.right() + px(GAP * scale) <= laid.way_out.left(),
                "{step}: {:?} runs into {:?}",
                caret,
                laid.way_out
            );
            let step_px = ButtonSizes::at(scale).step;
            let buttons = laid.rule.right() - px(PAD_X * scale + 2. * step_px);
            assert!(
                (laid.way_out.right() - buttons).abs() < px(0.01),
                "{step}: the pin and the clear button keep their room"
            );
        }
    }
    assert_eq!(catalogs, 50, "English and all 49 translations");
}
