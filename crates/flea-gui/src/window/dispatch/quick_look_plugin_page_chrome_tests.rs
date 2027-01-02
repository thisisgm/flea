use super::*;
use flea::i18n::{I18n, Paths};
use gpui::{Bounds, Pixels};

fn size_and_type(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    width: f32,
) {
    cx.simulate_resize(size(px(width), px(800.)));
    shell.update(cx, |shell, cx| {
        let patch = jsondoc::parse(r#"{"display":{"textSize":{"mode":20}}}"#).unwrap();
        shell.launch.settings.data = flea::uistate::patched(&shell.launch.settings.data, &patch)
            .expect("large text setting");
        shell.sync_font_settings(cx);
        assert_eq!(shell.active_typeface().body, px(20.));
    });
}

fn catalog(language: &str) -> I18n {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = crate::dirwake::tests::scratch("plugin-preview-locale");
    let catalog = I18n::load_with_session(
        Paths {
            omarchy: scratch.path().into(),
            language_file: scratch.path().join("language"),
            catalogs: vec![root.join("i18n")],
        },
        vec![("LANG".into(), format!("{language}.UTF-8"))],
    );
    assert_eq!(catalog.language(), language);
    catalog
}

fn apply_locale(rig: &mut Rig, catalog: Arc<I18n>) {
    rig.shell.update(&mut rig.cx, |shell, cx| {
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: 2,
                catalog,
            },
            cx,
        );
    });
    draw(&mut rig.cx);
}

fn at_page(rig: &mut Rig, index: u32, picture: Option<&Path>) {
    update_look(rig, |look, cx| {
        let mut subject = look.subject().unwrap().clone();
        if let Some(path) = picture {
            subject.body = Body::Image {
                path: path.into(),
                w: 120.,
                h: 240.,
            };
        }
        look.open_with_plugin_page(
            subject,
            true,
            Some(PluginPage {
                index,
                total: 10_000,
                picture: picture.map(|path| Arc::new(std::fs::File::open(path).unwrap())),
            }),
            cx,
        );
    });
}

fn bounds(rig: &mut Rig, selector: &'static str) -> Bounds<Pixels> {
    rig.cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

fn assert_unclipped(rig: &mut Rig, bar: Bounds<Pixels>, card: Bounds<Pixels>, id: &'static str) {
    let control = bounds(rig, id);
    let visible = control.intersect(&bar).intersect(&card);
    assert!(
        visible.size.width >= px(24.) && visible.size.height >= px(24.) && visible == control,
        "{id}: {visible:?} clipped from {control:?} in {bar:?} within {card:?}"
    );
}

fn assert_held_png(cx: &mut TestAppContext, width: f32) {
    let fixture = crate::dirwake::tests::scratch("plugin-held-header");
    let png = fixture.path().join("tall.png");
    png_fixture(&png);
    let mut rig = Rig::with_setup(cx, "png", |shell, cx| size_and_type(shell, cx, width));
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, &png_reply(&png, 10_000));
    at_page(&mut rig, 9_998, Some(&png));
    let card = bounds(&mut rig, "pv1-card");
    let bar = bounds(&mut rig, "pv1-bar");
    let close = bounds(&mut rig, "pv1-close");

    rig.key("down");
    let (cursor, busy, stopped) = rig.shell.read_with(&rig.cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.pane.cursor, host.pane.busy(), host.stopped)
    });
    assert_eq!((cursor, busy, stopped), (1, false, false));
    assert!(matches!(body(&rig.shell, &mut rig.cx), Some(Body::Pending)));
    rig.ask(0, "/files/b.torrent");
    assert_eq!(bounds(&mut rig, "pv1-card-held"), card);
    assert_eq!(bounds(&mut rig, "pv1-bar"), bar);
    assert_eq!(bounds(&mut rig, "pv1-close"), close);
    assert_unclipped(&mut rig, bar, card, "pv1-close");
}

#[gpui::test]
fn quick_look_plugin_pages_held_png_keeps_header_at_560(cx: &mut TestAppContext) {
    assert_held_png(cx, 560.);
}

#[gpui::test]
fn quick_look_plugin_pages_held_png_keeps_header_at_1280(cx: &mut TestAppContext) {
    assert_held_png(cx, 1280.);
}

fn assert_translated_text(cx: &mut TestAppContext, language: &str, count: &str) {
    let mut rig = Rig::with_setup(cx, "text", |shell, cx| size_and_type(shell, cx, 560.));
    let locale = Arc::new(catalog(language));
    apply_locale(&mut rig, locale.clone());
    let text = jsondoc::render_compact(&Json::Str(format!("{}x", "x\n".repeat(999))));
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(
        &initial,
        &format!(r#"{{"op":"preview","text":{text},"pages":10000}}"#),
    );
    let code = rig.code();
    let translated = format!("{} {count}", locale.locale().format_count(1000));
    assert_eq!(
        code.read_with(&rig.cx, |code, _| code.count_label(&locale))
            .as_deref(),
        Some(translated.as_str())
    );

    // Check the last page first: its widest counter exposes the crowded header.
    for (index, prev, next) in [
        (9_999, "pv1-strip-0", "pv1-disabled-pv1-mark:chevron-right"),
        (0, "pv1-disabled-pv1-mark:chevron-left", "pv1-strip-1"),
    ] {
        at_page(&mut rig, index, None);
        let bar = bounds(&mut rig, "pv1-bar");
        let card = bounds(&mut rig, "pv1-card");
        for id in [prev, next, "pv1-close"] {
            assert_unclipped(&mut rig, bar, card, id);
        }
        let counter = bounds(&mut rig, "pv1-counter");
        assert_eq!(counter.intersect(&bar).intersect(&card), counter);
    }
}

#[gpui::test]
fn quick_look_plugin_pages_german_large_text_keeps_header_controls(cx: &mut TestAppContext) {
    assert_translated_text(cx, "de", "Zeilen");
}

#[gpui::test]
fn quick_look_plugin_pages_slovak_large_text_keeps_header_controls(cx: &mut TestAppContext) {
    assert_translated_text(cx, "sk", "riadkov");
}

fn assert_expanded_failure(
    rig: &mut Rig,
    good: &str,
    bad: &str,
    notice: &'static str,
    mut assert_page: impl FnMut(&mut Rig),
) {
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, good);
    rig.key("e");
    rig.key("tab");
    rig.assert_focus(Hit::Strip(1));

    rig.key("enter");
    let obsolete = rig.ask(1, "/files/a.torrent");
    rig.key("left");
    rig.answer(&obsolete, bad);
    assert!(rig.cx.debug_bounds(notice).is_none());
    assert_page(rig);

    rig.key("enter");
    let refused = rig.ask(1, "/files/a.torrent");
    rig.answer(&refused, bad);
    assert_page(rig);
    rig.assert_focus(Hit::Strip(1));
    assert_eq!(counter(rig).as_deref(), Some("1 / 3"));
    let card = bounds(rig, "pv1-card");
    let message = bounds(rig, notice);
    assert!(message.size.width > px(0.) && message.size.height > px(0.));
    assert_eq!(message.intersect(&card), message);

    rig.key("enter");
    let next = rig.ask(1, "/files/a.torrent");
    rig.answer(&next, good);
    assert_eq!(counter(rig).as_deref(), Some("2 / 3"));
    rig.assert_focus(Hit::Strip(1));
    assert!(rig.cx.debug_bounds(notice).is_none());

    rig.key("enter");
    let refused = rig.ask(2, "/files/a.torrent");
    rig.answer(&refused, bad);
    assert!(rig.cx.debug_bounds(notice).is_some());
    rig.key("down");
    rig.ask(0, "/files/b.torrent");
    assert!(rig.cx.debug_bounds(notice).is_none());
    rig.key("escape");
    assert!(rig.cx.debug_bounds(notice).is_none());
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_text_paints_localized_error(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    apply_locale(&mut rig, Arc::new(catalog("de")));
    assert_expanded_failure(
        &mut rig,
        r#"{"op":"preview","text":"First","pages":3}"#,
        r#"{"op":"error","message":"broken page"}"#,
        "pv1-turn-error:Die Vorschauaktion ist fehlgeschlagen.",
        |rig| rig.assert_text("First"),
    );
}

#[gpui::test]
fn quick_look_plugin_pages_expanded_png_paints_raster_refusal(cx: &mut TestAppContext) {
    let fixture = crate::dirwake::tests::scratch("plugin-expanded-refusal");
    let good = fixture.path().join("good.png");
    let bad = fixture.path().join("bad.png");
    png_fixture(&good);
    std::fs::write(&bad, b"unreadable PNG").unwrap();
    let mut rig = Rig::new(cx, "png");
    let mut first = None;
    let mut assert_pixels = |rig: &mut Rig| {
        let actual = pixels(rig).unwrap();
        let shown = first.get_or_insert_with(|| actual.clone());
        assert!(Arc::ptr_eq(shown, &actual));
    };
    assert_expanded_failure(
        &mut rig,
        &png_reply(&good, 3),
        &png_reply(&bad, 3),
        "pv1-turn-error:Preview action failed.",
        &mut assert_pixels,
    );
}

#[path = "quick_look_plugin_turn_notice_tests.rs"]
mod turn_notice;
