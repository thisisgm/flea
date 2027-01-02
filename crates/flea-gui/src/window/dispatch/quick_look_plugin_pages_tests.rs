use super::*;
use crate::{
    g2::quick_look_overlay::{doc::View, Hit},
    state::Shell,
};
use gpui::{Entity, Modifiers, VisualTestContext};

pub(super) fn paged_previewer(output: &str) -> Plugin {
    let mut plugin = previewer();
    let Some((_, Json::Obj(fields))) = plugin
        .manifest
        .blocks
        .iter_mut()
        .find(|(key, _)| key == "previewer")
    else {
        panic!("previewer declaration");
    };
    fields.retain(|(key, _)| key != "output");
    fields.push(("output".into(), Json::Str(output.into())));
    fields.push(("pages".into(), Json::Bool(true)));
    plugin
}

struct Rig {
    shell: Entity<Shell>,
    cx: VisualTestContext,
    output: async_channel::Sender<BackendEvent>,
    lines: Box<dyn FnMut() -> Option<String>>,
    _pane_lines: super::super::preview_tests::Lines,
}

impl Rig {
    fn new(cx: &mut TestAppContext, kind: &str) -> Self {
        Self::with_setup(cx, kind, |_, _| {})
    }

    fn with_setup(
        cx: &mut TestAppContext,
        kind: &str,
        setup: impl FnOnce(&Entity<Shell>, &mut VisualTestContext),
    ) -> Self {
        let (shell, mut cx, pane_lines) = opened(cx);
        setup(&shell, &mut cx);
        let (owner, lines) = Backend::test_lines();
        let output = owner.test_output();
        cx.update(|_, cx| {
            crate::g2::plugins::service(cx).update(cx, |host, cx| host.test_attach(owner, cx))
        });
        let mut other = paged_previewer(kind);
        other.manifest.id = "example.other".into();
        output
            .try_send(BackendEvent::Plugins(wire::listing_line(&Listing {
                id: 0,
                plugins: vec![paged_previewer(kind), other],
            })))
            .unwrap();
        draw(&mut cx);
        let mime = "application-x-bittorrent";
        land(
            &shell,
            &mut cx,
            "/files",
            vec![file("a.torrent", mime), file("b.torrent", mime)],
            1,
        );
        set_cursor(&shell, &mut cx, 0);
        press(&mut cx, "space");
        Self {
            shell,
            cx,
            output,
            lines: Box::new(lines),
            _pane_lines: pane_lines,
        }
    }

    fn ask(&mut self, page: u32, file: &str) -> Json {
        let asks = preview_asks(&mut self.lines);
        assert_eq!(asks.len(), 1, "page {page} of {file}: {asks:?}");
        let asked = asks.into_iter().next().unwrap();
        assert_eq!(
            asked.get("plugin").and_then(Json::as_str),
            Some("example.torrent-preview")
        );
        let request = asked.get("request").unwrap();
        assert_eq!(
            request.get("page").and_then(Json::as_f64),
            Some(page.into())
        );
        assert_eq!(
            request.get("paths").and_then(Json::as_array),
            Some([Json::Str(file.into())].as_slice())
        );
        asked
    }

    fn answer(&mut self, asked: &Json, message: &str) {
        let id = asked.get("id").and_then(Json::as_f64).unwrap();
        self.output
            .try_send(BackendEvent::Plugins(format!(
                r#"{{"t":"pluginruntime","id":{id},"plugin":"example.torrent-preview","ok":true,"message":{message}}}"#
            )))
            .unwrap();
        draw(&mut self.cx);
    }

    fn key(&mut self, key: &str) {
        press(&mut self.cx, key);
    }

    fn click(&mut self, control: &'static str) {
        let bounds = self.cx.debug_bounds(control).expect("painted control");
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        draw(&mut self.cx);
    }

    fn code(&mut self) -> Entity<crate::g2::doc_preview::code::CodeView> {
        let Some(Body::Doc(doc)) = body(&self.shell, &mut self.cx) else {
            panic!("text preview expected");
        };
        let View::Code(code) = doc.view else {
            panic!("plain text preview expected");
        };
        code
    }

    fn assert_text(&mut self, expected: &str) {
        let code = self.code();
        assert_eq!(
            code.read_with(&self.cx, |code, _| code.lines.plain_lines()[0].clone()),
            expected
        );
    }

    fn assert_focus(&mut self, expected: Hit) {
        let focus = self.shell.read_with(&self.cx, |shell, cx| {
            shell.quick_look.as_ref().unwrap().view.read(cx).focused()
        });
        assert_eq!(focus, Some(expected));
    }
}

#[gpui::test]
fn quick_look_plugin_pages_text_shows_pdf_pager(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    let initial = rig.ask(0, "/files/a.torrent");
    let text = jsondoc::render_compact(&Json::Str(format!(
        "First page\n{}",
        "content\n".repeat(200)
    )));
    rig.answer(
        &initial,
        &format!(r#"{{"op":"preview","text":{text},"pages":3}}"#),
    );
    assert!(
        rig.cx.debug_bounds("pv1-counter").is_some(),
        "shared PDF page counter"
    );
    assert!(
        rig.cx.debug_bounds("pv1-strip-0").is_none(),
        "previous is disabled on page 0"
    );
    rig.key("tab");
    rig.assert_focus(Hit::Strip(1));
    rig.key("enter");
    let next = rig.ask(1, "/files/a.torrent");
    let text = jsondoc::render_compact(&Json::Str(format!(
        "Second page\n{}",
        "more content\n".repeat(200)
    )));
    rig.answer(
        &next,
        &format!(r#"{{"op":"preview","text":{text},"pages":2}}"#),
    );
    rig.assert_text("Second page");
    assert_eq!(
        rig.code()
            .read_with(&rig.cx, |code, _| code.observed_scroll_y()),
        0.
    );
    assert!(
        rig.cx.debug_bounds("pv1-strip-1").is_none(),
        "new, smaller count disables next"
    );
    rig.assert_focus(Hit::Strip(0));
    rig.key("pagedown");
    assert!(
        preview_asks(&mut rig.lines).is_empty(),
        "the reduced count is enforced"
    );
    rig.click("pv1-strip-0");
    let previous = rig.ask(0, "/files/a.torrent");
    rig.answer(
        &previous,
        r#"{"op":"preview","text":"First page","pages":1}"#,
    );
    rig.assert_text("First page");
    assert!(rig.cx.debug_bounds("pv1-counter").is_none());
    rig.key("escape");
    assert_eq!(
        super::super::preview_tests::context(&rig.shell, &mut rig.cx),
        flea::keys::Context::Listing
    );
}

#[gpui::test]
fn quick_look_plugin_pages_coalesces_stale_replies_and_keeps_the_page_on_error(
    cx: &mut TestAppContext,
) {
    let mut rig = Rig::new(cx, "text");
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, r#"{"op":"preview","text":"First","pages":4}"#);
    rig.key("pagedown");
    let old = rig.ask(1, "/files/a.torrent");
    rig.key("pagedown");
    assert!(preview_asks(&mut rig.lines).is_empty());
    rig.answer(&old, r#"{"op":"preview","text":"Stale","pages":4}"#);
    rig.assert_text("First");
    let latest = rig.ask(2, "/files/a.torrent");
    rig.answer(&latest, r#"{"op":"preview","text":"Third","pages":4}"#);
    rig.assert_text("Third");

    rig.key("pagedown");
    let error = rig.ask(3, "/files/a.torrent");
    rig.answer(&error, r#"{"op":"error","message":"broken page"}"#);
    rig.assert_text("Third");
    rig.key("pageup");
    let old_file = rig.ask(1, "/files/a.torrent");
    rig.key("down");
    let next_file = rig.ask(0, "/files/b.torrent");
    rig.answer(
        &old_file,
        r#"{"op":"preview","text":"Wrong file","pages":4}"#,
    );
    rig.answer(
        &next_file,
        r#"{"op":"preview","text":"Other file","pages":2}"#,
    );
    rig.assert_text("Other file");

    rig.key("pagedown");
    let closing = rig.ask(1, "/files/b.torrent");
    rig.key("escape");
    rig.answer(&closing, r#"{"op":"preview","text":"Closed","pages":2}"#);
    assert!(body(&rig.shell, &mut rig.cx).is_none());
    assert!(
        preview_asks(&mut rig.lines).is_empty(),
        "a failed turn never tries another plugin"
    );
}

#[gpui::test]
fn quick_look_plugin_pages_png_keeps_the_displayed_inode_and_updates_picture_fit(
    cx: &mut TestAppContext,
) {
    let mut rig = Rig::new(cx, "png");
    let fixture = crate::dirwake::tests::scratch("plugin-pages-png");
    let first = fixture.path().join("first.png");
    let second = fixture.path().join("second.png");
    image::RgbaImage::from_pixel(360, 240, image::Rgba([42, 99, 144, 255]))
        .save(&first)
        .unwrap();
    image::RgbaImage::from_pixel(240, 360, image::Rgba([144, 99, 42, 255]))
        .save(&second)
        .unwrap();

    let png = |path: &std::path::Path, w, h| {
        let path = jsondoc::render_compact(&Json::Str(path.to_string_lossy().into_owned()));
        format!(r#"{{"op":"preview","png":{path},"width":{w},"height":{h},"pages":2}}"#)
    };
    let ask = rig.ask(0, "/files/a.torrent");
    rig.answer(&ask, &png(&first, 360, 240));
    assert!(rig.cx.debug_bounds("pv1-counter").is_some());
    let first_fit = rig.cx.debug_bounds("pv1-picture").unwrap();
    assert!(first_fit.size.width > first_fit.size.height);
    let Some(Body::Image { path, .. }) = body(&rig.shell, &mut rig.cx) else {
        panic!("plugin picture");
    };
    assert!(first.is_absolute() && fixture.path().join(".flea-test-sandbox").is_file());
    std::fs::remove_file(&first).unwrap();
    assert!(
        path.is_file(),
        "the PNG remains readable after cache eviction"
    );

    rig.key("pagedown");
    let ask = rig.ask(1, "/files/a.torrent");
    rig.answer(&ask, &png(&second, 240, 360));
    let second_fit = rig.cx.debug_bounds("pv1-picture").unwrap();
    assert!(second_fit.size.width < second_fit.size.height);
    rig.key("pageup");
    let ask = rig.ask(0, "/files/a.torrent");
    image::RgbaImage::from_pixel(360, 240, image::Rgba([42, 99, 144, 255]))
        .save(&first)
        .unwrap();
    rig.answer(&ask, &png(&first, 360, 240));
    assert!(rig.cx.debug_bounds("pv1-counter").is_some());
    assert_eq!(rig.cx.debug_bounds("pv1-picture"), Some(first_fit));
    rig.key("escape");
}

#[gpui::test]
fn quick_look_plugin_pages_omitted_count_keeps_the_single_page_view(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    let initial = rig.ask(0, "/files/a.torrent");
    rig.answer(&initial, r#"{"op":"preview","text":"Single page"}"#);
    rig.assert_text("Single page");
    assert!(rig.cx.debug_bounds("pv1-counter").is_none());
    rig.key("pagedown");
    assert!(preview_asks(&mut rig.lines).is_empty());
}

#[path = "quick_look_plugin_pages_regression_tests.rs"]
mod regressions;
