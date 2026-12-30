//! Every language at every text size: Remember password and its hint are read whole, and no row rests cut by the body's edge.
use super::{
    dialog::Focus, drawing::Rect, input_tests::palette, store_tests::Root, view::NetworkView,
};
use crate::list::{bench::bench_typeface, Typeface};
use flea::i18n::{I18n, Paths};
use gpui::{
    prelude::*, px, size, Context, Entity, Render, TestAppContext, VisualTestContext, Window,
};
use std::{borrow::Cow, fs, path::Path, sync::Arc};

const SIZES: [u32; 3] = [12, 14, 20];
const WINDOWS: [(f32, f32); 2] = [(1280., 800.), (680., 720.)];
const PSEUDO: &str = r#"{
"network.password_hint":"[The password is not saved. The password is not saved.]",
"network.remember_password":"[Remember password Remember password]",
"network.remember_hint":"[Saved in the system keyring. Saved in the system keyring.]"}"#;

/// The card in the shipped face, measured with real font metrics.
struct Host(Entity<NetworkView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::div()
            .size_full()
            .font(bench_typeface().font)
            .child(self.0.clone())
    }
}

fn app() -> TestAppContext {
    let font = gpui_platform::current_platform(true).text_system();
    let cx = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(font)
        .build();
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        let face = include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf");
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(face.as_slice())])
            .unwrap();
    });
    cx
}

fn catalog(root: &Root, catalogs: &Path, code: &str) -> Arc<I18n> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let language = root.0.join("language");
    fs::write(&language, code).unwrap();
    let catalog = I18n::load(Paths {
        omarchy: repo.join("src/ui_logic_open_with_properties/fixtures"),
        language_file: language,
        catalogs: vec![catalogs.into(), repo.join("i18n")],
    });
    assert_eq!(catalog.language(), code);
    Arc::new(catalog)
}

fn open(cx: &mut TestAppContext, catalog: Arc<I18n>) -> (Entity<NetworkView>, VisualTestContext) {
    let (host, mut cx) =
        cx.add_window_view(|_, cx| Host(cx.new(|cx| NetworkView::new(catalog, palette(), cx))));
    let card = host.read_with(&cx, |host, _| host.0.clone());
    cx.update(|window, cx| {
        window.activate_window();
        card.update(cx, |v, cx| {
            v.open(window, cx);
            v.model.form.host = "nas.local".into();
            v.model.form.path = "media".into();
            v.changed(cx);
        });
    });
    (card, cx)
}

fn at(cx: &mut VisualTestContext, text: u32, (width, height): (f32, f32)) {
    cx.update(|_, cx| cx.set_global::<Typeface>(bench_typeface().at_base(text)));
    cx.simulate_resize(size(px(width), px(height)));
}

fn focus(cx: &mut VisualTestContext, card: &Entity<NetworkView>, user: &str, focus: Focus) {
    card.update(cx, |v, cx| {
        v.model.form.user = user.into();
        v.model.focus = focus;
        v.load_input();
        v.changed(cx);
    });
    draw(cx);
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

/// How much of a row's height the body paints; under a pixel of a line is its empty leading.
fn seen(row: Rect, body: Rect) -> f32 {
    ((row.y + row.h).min(body.y + body.h) - row.y.max(body.y)).max(0.)
}

fn assert_whole_rows(view: &NetworkView, case: &str) {
    let d = view.drawn.borrow();
    let body = d.shown.unwrap();
    let w = &view.words;
    let actions = [w.discover.as_str(), &w.cancel, view.action_label()];
    let lines = d.text.iter();
    let lines = lines.filter(|t| t.clip.is_some() && !actions.contains(&&*t.source));
    let lines = lines.map(|t| (t.source.to_string(), t.rect));
    for (name, row) in lines {
        let part = seen(row, body);
        assert!(
            part <= 1.01 || part >= row.h - 1.01,
            "{case}: {name} shows {part} of {} px",
            row.h
        );
    }
    // A field's border may snap half a pixel, so a hidden one stays clear of the edge.
    for (name, row) in &d.fields {
        let near = Rect {
            y: row.y - 0.9,
            h: row.h + 1.8,
            ..*row
        };
        assert!(
            seen(near, body) == 0. || seen(*row, body) >= row.h - 0.01,
            "{case}: {name:?} leaves a sliver"
        );
    }
    if let Some((_, hit)) = d.hits.iter().find(|(f, _)| *f == view.model.focus) {
        assert!(hit.h >= crate::controls::HIT_MIN, "{case}: focus is hidden");
    } else {
        panic!("{case}: {:?} has no target", view.model.focus);
    }
}

/// The hint's left edge, once the checkbox label, the hint and the address are each found whole.
fn assert_password_rows(view: &NetworkView, offered: bool, case: &str) -> f32 {
    let d = view.drawn.borrow();
    let body = d.shown.unwrap();
    let s = view.scale;
    let line = |source: &str| {
        let found = d.text.iter().find(|t| &*t.source == source);
        let text = found.unwrap_or_else(|| panic!("{case}: no line reads {source:?}"));
        let width = f32::from(text.run.line().width);
        assert!(
            width <= text.rect.w,
            "{case}: {source:?} is {width} px wide"
        );
        assert!(
            seen(text.rect, body) >= text.rect.h - 0.01,
            "{case}: {source:?} is cut"
        );
        text.rect
    };
    let field = d
        .fields
        .iter()
        .find(|(f, _)| *f == Focus::Password)
        .unwrap()
        .1;
    let hint = line(view.password_note());
    let address = line(&view.model.form.uri().unwrap());
    let mut rows = vec![field];
    let label = d.text.iter().any(|t| *t.source == view.words.remember);
    assert_eq!(label, offered, "{case}");
    if offered {
        rows.push(line(&view.words.remember));
    }
    rows.extend([hint, address]);
    for pair in rows.windows(2) {
        let gap = pair[1].y - pair[0].y - pair[0].h;
        assert!(gap >= 5.9 * s, "{case}: rows {gap} px apart");
    }
    let buttons = super::geometry::button_top(d.body_height, s);
    let gap = buttons - address.y - address.h;
    assert!(gap >= 11.9 * s, "{case}: {gap} px above the buttons");
    hint.x
}

// Quarters of the roster, so the test threads share the shaping.
#[test]
fn remember_and_its_hint_read_whole_in_every_language_and_text_size_0() {
    every_language(0);
}
#[test]
fn remember_and_its_hint_read_whole_in_every_language_and_text_size_1() {
    every_language(1);
}
#[test]
fn remember_and_its_hint_read_whole_in_every_language_and_text_size_2() {
    every_language(2);
}
#[test]
fn remember_and_its_hint_read_whole_in_every_language_and_text_size_3() {
    every_language(3);
}

fn every_language(quarter: usize) {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    let mut codes: Vec<String> = fs::read_dir(repo)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("flea.json").is_file())
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    codes.sort();
    assert_eq!(codes.len(), 50);
    for named in ["fr", "de", "es-MX", "ga", "ar"] {
        assert!(codes.iter().any(|code| code == named));
    }
    let root = Root::new();
    let pseudo = root.0.join("pseudo");
    fs::create_dir_all(pseudo.join("de")).unwrap();
    fs::write(pseudo.join("de/flea.json"), PSEUDO).unwrap();
    let mut app = app();
    let cases = codes
        .iter()
        .map(|code| (code.as_str(), Path::new("/nonexistent")))
        .chain([("de", pseudo.as_path())])
        .skip(quarter)
        .step_by(4);
    for (code, catalogs) in cases {
        let (card, mut cx) = open(&mut app, catalog(&root, catalogs, code));
        let stand_in = catalogs == pseudo;
        assert_eq!(
            card.read_with(&cx, |v, _| v.words.remember.starts_with('[')),
            stand_in
        );
        for text in SIZES {
            for window in WINDOWS {
                at(&mut cx, text, window);
                let case = format!("{code} pseudo={stand_in} text {text} {window:?}");
                focus(&mut cx, &card, "", Focus::Password);
                let rest = card.read_with(&cx, |v, _| assert_password_rows(v, false, &case));
                for ticked in [false, true] {
                    for stop in [Focus::Password, Focus::Eye, Focus::Remember, Focus::Connect] {
                        card.update(&mut cx, |v, _| v.model.remember = ticked);
                        focus(&mut cx, &card, "sam", stop);
                        let case = format!("{case} {stop:?} ticked={ticked}");
                        card.read_with(&cx, |v, _| {
                            assert_whole_rows(v, &case);
                            let hint = assert_password_rows(v, true, &case);
                            assert_eq!(hint, rest, "{case}: the hint moved sideways");
                        });
                    }
                }
                card.update(&mut cx, |v, _| v.model.remember = false);
            }
        }
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn the_keyboard_never_rests_on_a_cut_row() {
    let root = Root::new();
    let mut app = app();
    let english = catalog(&root, Path::new("/nonexistent"), "en");
    let (card, mut cx) = open(&mut app, english);
    for text in SIZES {
        for window in WINDOWS.into_iter().chain([(900., 700.), (680., 480.)]) {
            at(&mut cx, text, window);
            for user in ["", "sam"] {
                for status in [None, Some("network.invalid_form")] {
                    card.update(&mut cx, |v, _| v.model.status = status);
                    focus(&mut cx, &card, user, Focus::Host);
                    for key in ["tab", "shift-tab"] {
                        for _ in 0..card.read_with(&cx, |v, _| v.model.ring().len()) {
                            card.read_with(&cx, |v, _| {
                                let case = format!(
                                    "text {text} {window:?} user {user:?} {status:?} {key} {:?}",
                                    v.model.focus
                                );
                                assert_whole_rows(v, &case);
                            });
                            cx.simulate_keystrokes(key);
                            draw(&mut cx);
                        }
                    }
                }
            }
        }
    }
}
