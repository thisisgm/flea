use super::super::{
    preview_tests::{close, drain as drain_look, draw, opened},
    previewtypes_fixture_tests::drain,
};
use super::host::{answer, ask, field, file, local, meta, open, open_with_preview, pump};
use crate::{
    backend::{Backend, Event},
    g2::{
        doc_preview::font::FontView,
        quick_look_overlay::{doc::View, Body},
    },
    state::Shell,
    window::{
        dispatch::test_shell::land,
        selection_preview::{docs::Doc, Mounted},
        u07_tests::read,
    },
};
use flea::ui_logic_doc_preview::font::{
    next_look_id, INKED_SHEET_FILES, SAMPLE_SIZES, SPECIMEN_LINES,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

#[path = "columns_preview_font_swap_tests.rs"]
mod swap_tests;

const SPECIMEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/vf-more-app-icon.png"
);

fn font_row(name: &str) -> flea::protocol::RowFacts {
    file(name, "font-x-generic", "OpenType font", 0o100644)
}

fn column(shell: &Entity<Shell>, cx: &VisualTestContext) -> Entity<FontView> {
    shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap().read(cx);
        match &preview
            .pending
            .as_ref()
            .or(preview.drawn.as_ref())
            .unwrap()
            .mounted
        {
            Mounted::Doc(Doc::Font(font)) => font.clone(),
            _ => panic!("the column mounts a font specimen"),
        }
    })
}

fn route(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) -> bool {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let event = Backend::test_reply_line(line);
            assert!(matches!(event, Event::Producer(_)));
            shell.quick_look_line(0, &event, window, cx)
                || shell.selection_preview_event(0, &event, window, cx)
        })
    })
}

fn rejected(id: u64) -> String {
    format!(r#"{{"t":"fontlooked","id":{id},"err":"bad font"}}"#)
}

fn font_reply(id: u64, files: &[&str]) -> String {
    let specimens = files
        .iter()
        .map(|path| format!(r#""{}""#, flea::json::escape(path)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"t":"fontlooked","id":{id},"family":"Inter","style":"Bold","glyphs":128,"files":[{specimens}]}}"#
    )
}

fn fallback_reply(id: u64) -> String {
    font_reply(id, &[SPECIMEN; SAMPLE_SIZES.len()])
}

struct InkedSheet(crate::dirwake::tests::Scratch);

impl InkedSheet {
    fn new() -> Self {
        let fixture = Self(crate::dirwake::tests::scratch("column-font"));
        let cell_height = 16;
        image::RgbaImage::from_fn(128, 3 * cell_height, |_, y| {
            image::Rgba([40 + 16 * (y / cell_height) as u8, 120, 200, 255])
        })
        .save(fixture.path())
        .expect("write code sample fixture");
        fixture
    }

    fn path(&self) -> String {
        self.0.path().join("code.png").to_str().unwrap().to_owned()
    }

    fn sheet_reply(&self, id: u64) -> String {
        let path = self.path();
        let mut files = [SPECIMEN; INKED_SHEET_FILES];
        files[SPECIMEN_LINES] = &path;
        font_reply(id, &files)
    }
}

fn quick_font(shell: &Entity<Shell>, cx: &VisualTestContext) -> Entity<FontView> {
    shell.read_with(cx, |shell, cx| {
        let host = shell.quick_look.as_ref().unwrap();
        let Body::Doc(doc) = &host.view.read(cx).subject().unwrap().body else {
            panic!("Quick Look mounts a document");
        };
        let View::Font(view) = &doc.view else {
            panic!("Quick Look mounts a font specimen");
        };
        view.clone()
    })
}

fn assert_static_at_rest(font: &Entity<FontView>, cx: &mut VisualTestContext) {
    // Let the retained card swap and paint before observing its idle frames.
    assert!(!pump(cx)
        .iter()
        .any(|line| line.contains(r#""c":"fontlook""#)));
    let painted = cx.read(|cx| {
        let font = font.read(cx);
        assert!(font.drawn());
        assert_eq!(font.shown.as_ref().unwrap().images.len(), INKED_SHEET_FILES);
        assert_eq!(font.page.asks, 1);
        assert_eq!(font.page.pending, 0);
        font.painted.get()
    });
    assert!(
        painted > 0,
        "the specimen was painted before observing idle"
    );
    cx.advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    assert!(!drain()
        .iter()
        .any(|line| line.contains(r#""c":"fontlook""#)));
    assert_eq!(cx.read(|cx| font.read(cx).painted.get()), painted);
}

#[gpui::test]
fn focused_quick_look_font_schedules_no_idle_paints(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    cx.scheduler().allow_parking();
    land(&shell, &mut cx, "/files", vec![font_row("Inter.ttf")], 1);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let asked = drain_look(&mut requests);
    let id = asked
        .iter()
        .find(|line| line.get("c").and_then(flea::jsondoc::Json::as_str) == Some("fontlook"))
        .and_then(|line| line.get("id"))
        .and_then(flea::jsondoc::Json::as_f64)
        .expect("Quick Look asked for a font") as u64;
    let sheet = InkedSheet::new();
    answer(&shell, &mut cx, &sheet.sheet_reply(id));
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewState", &[]), "font");
    let card = quick_font(&shell, &cx);
    assert_static_at_rest(&card, &mut cx);
    assert!(drain_look(&mut requests)
        .iter()
        .all(|line| line.get("c").and_then(flea::jsondoc::Json::as_str) != Some("fontlook")));
    assert_eq!(
        cx.update(|window, cx| window.run_next_frame_callbacks(cx)),
        0
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn column_font_waits_for_the_specimen_and_routes_replies_beside_quick_look(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, "/files");
    cx.scheduler().allow_parking();
    cx.update(|window, _| window.activate_window());
    land(&shell, &mut cx, "/files", vec![font_row("Inter.OTF")], 1);
    let lines = local(&shell, &mut cx, "/files");
    let request = ask(&lines, "fontlook");
    assert!(request.contains(r#""slot":"column""#));
    assert!(request.contains(r#""path":"/files/Inter.OTF""#));
    assert!(request.contains(r#""specimen":"sheet","inks":["#));
    let id = field(request, "id");
    meta(&shell, &mut cx, &lines, "");
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "loading");
    let packed = InkedSheet::new();
    answer(&shell, &mut cx, &packed.sheet_reply(id));
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "font");
    assert_eq!(read(&shell, &mut cx, "columnFrameReady", &[]), "true");
    assert!(!drain()
        .iter()
        .any(|line| line.contains(r#""c":"fontlook""#)));
    let font = column(&shell, &cx);
    cx.read(|cx| {
        let facts = font.read(cx).facts_text().expect("shown specimen facts");
        assert_eq!(
            facts, "Inter \u{b7} Bold",
            "file size belongs to the footer"
        );
    });
    assert_static_at_rest(&font, &mut cx);

    let foreground = cx.update(|_, cx| {
        let mut theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        theme.foreground = theme.accent;
        cx.set_global(theme);
        crate::g2::doc_preview::markdown::style::hex(theme.foreground)
    });
    let lines = pump(&mut cx);
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains(r#""c":"fontlook""#))
            .count(),
        1,
        "a live palette change asks once"
    );
    let changed = ask(&lines, "fontlook");
    assert!(changed.contains(&format!(r#""fg":"{foreground}""#)));
    let changed = field(changed, "id");
    assert_ne!(id, changed);
    assert_eq!(read(&shell, &mut cx, "columnFrameReady", &[]), "true");

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.open_quick_look(0, window, cx));
        })
    });
    let lines = pump(&mut cx);
    let quick = field(ask(&lines, "fontlook"), "id");
    assert_ne!(quick, changed);
    let card = quick_font(&shell, &cx);
    assert!(!route(&shell, &mut cx, &rejected(id)));
    assert!(!route(&shell, &mut cx, &rejected(next_look_id())));
    assert!(route(&shell, &mut cx, &rejected(changed)));
    assert!(cx.read(|cx| font.read(cx).refusal().is_some()));
    assert!(cx.read(|cx| card.read(cx).refusal().is_none()));
    assert!(route(&shell, &mut cx, &rejected(quick)));
    assert!(cx.read(|cx| card.read(cx).refusal().is_some()));

    cx.simulate_keystrokes("escape");
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "error");
    assert_eq!(read(&shell, &mut cx, "columnFrameReady", &[]), "false");
    assert!(!read(&shell, &mut cx, "columnFailure", &[]).is_empty());

    cx.simulate_keystrokes("alt-p");
    assert!(pump(&mut cx)
        .iter()
        .all(|line| !line.contains(r#""c":"fontlook""#)));
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "");
    assert!(!cx.read(|cx| font.read(cx).page.active));
    assert!(!route(&shell, &mut cx, &packed.sheet_reply(changed)));

    cx.simulate_keystrokes("alt-p");
    let lines = pump(&mut cx);
    let reopened = field(ask(&lines, "fontlook"), "id");
    assert_ne!(reopened, changed);
    meta(&shell, &mut cx, &lines, "");
    answer(&shell, &mut cx, &packed.sheet_reply(reopened));
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "font");
    assert_eq!(read(&shell, &mut cx, "columnFrameReady", &[]), "true");
    close(&shell, &mut cx);
}

#[gpui::test]
fn font_footer_honors_compact_and_full_facts_without_document_counts(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    cx.scheduler().allow_parking();
    land(&shell, &mut cx, "/files", vec![font_row("Inter.ttf")], 1);
    let lines = local(&shell, &mut cx, "/files");
    let id = field(ask(&lines, "fontlook"), "id");
    meta(&shell, &mut cx, &lines, r#","lines":0"#);
    answer(&shell, &mut cx, &fallback_reply(id));
    pump(&mut cx);

    let footer = |cx: &VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            let preview = shell.selection_preview(0).unwrap().read(cx);
            let frame = preview.drawn.as_ref().unwrap();
            assert_eq!(frame.facts.as_ref().unwrap().lines, Some(0));
            preview.compact(frame, cx)
        })
    };
    assert_eq!(
        footer(&cx),
        ("OpenType font".into(), " \u{b7} 600 B".into())
    );
    assert!(cx.debug_bounds("column-preview-fact-0").is_none());
    let compact = cx.debug_bounds("column-preview-frame").unwrap();

    cx.simulate_keystrokes("i");
    pump(&mut cx);
    let facts = read(&shell, &mut cx, "previewFacts", &[]);
    let labels = facts
        .split('|')
        .map(|row| row.split_once('=').unwrap().0)
        .collect::<Vec<_>>();
    assert_eq!(labels, ["Kind", "Size", "Modified", "Mode"]);
    assert!(cx.debug_bounds("column-preview-fact-3").is_some());
    let full = cx.debug_bounds("column-preview-frame").unwrap();
    assert!(full.size.height < compact.size.height);
    assert!(
        full.size.height > full.size.width,
        "the specimen keeps a tall frame"
    );

    cx.simulate_keystrokes("i");
    pump(&mut cx);
    assert_eq!(
        footer(&cx),
        ("OpenType font".into(), " \u{b7} 600 B".into())
    );
    assert!(cx.debug_bounds("column-preview-fact-0").is_none());
    assert_eq!(cx.debug_bounds("column-preview-frame"), Some(compact));
    close(&shell, &mut cx);
}

#[gpui::test]
fn manual_and_remote_column_fonts_only_ask_on_load_and_retire_with_the_row(
    cx: &mut TestAppContext,
) {
    for (mode, storage) in [("manual", "local"), ("automatic", "network")] {
        let (shell, mut cx) = open_with_preview(cx, "/files", None, mode);
        land(
            &shell,
            &mut cx,
            "/files",
            vec![font_row("First.ttf"), font_row("Second.ttc")],
            1,
        );
        answer(
            &shell,
            &mut cx,
            &format!(
                r#"{{"t":"fsinfo","path":"/files","fs":"test","dev":1,"total":100,"free":90,"class":"{storage}"}}"#
            ),
        );
        assert!(
            !pump(&mut cx)
                .iter()
                .any(|line| line.contains(r#""c":"fontlook""#)),
            "{mode}/{storage} must hold"
        );
        assert_eq!(read(&shell, &mut cx, "columnManualHold", &[]), "true");
        cx.simulate_keystrokes("ctrl-space");
        let lines = pump(&mut cx);
        let request = ask(&lines, "fontlook");
        assert!(request.contains(r#""path":"/files/First.ttf""#));
        let id = field(request, "id");
        let old = column(&shell, &cx);
        cx.simulate_keystrokes("down");
        let lines = pump(&mut cx);
        assert!(!lines.iter().any(|line| line.contains(r#""c":"fontlook""#)));
        assert!(!cx.read(|cx| old.read(cx).page.active));
        assert!(!route(
            &shell,
            &mut cx,
            &format!(r#"{{"t":"fontlooked","id":{id},"err":"stale"}}"#),
        ));
        cx.simulate_keystrokes("ctrl-space");
        let lines = pump(&mut cx);
        let request = ask(&lines, "fontlook");
        assert!(request.contains(r#""path":"/files/Second.ttc""#));
        assert_ne!(field(request, "id"), id);
        close(&shell, &mut cx);
    }
}

#[path = "font_polish_tests.rs"]
mod polish_tests;
