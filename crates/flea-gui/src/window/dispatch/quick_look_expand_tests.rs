//! Issue #517: e expands and toggles back every Quick Look kind, and preview.quickLookExpanded opens cards expanded.
use super::{
    super::{
        preview_tests::{close, draw, file, press},
        quick_look_body_tests::mounted,
        test_shell::{land, row, set_cursor},
    },
    media_readers::mounted_view,
};
use crate::{g2::quick_look_overlay::doc::View, window::u07_tests::read};
use flea::jsondoc::{self, Json};
use gpui::{px, size, Bounds, Pixels, TestAppContext};

#[path = "quick_look_expand_close_tests.rs"]
mod close_tests;

pub(super) fn open_row(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    index: usize,
) {
    set_cursor(shell, cx, index);
    press(cx, "space");
}

fn card_bounds(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
) -> (Bounds<Pixels>, gpui::Size<Pixels>, bool) {
    cx.update(|window, cx| {
        let viewport = window.viewport_size();
        let view = shell
            .read(cx)
            .quick_look
            .as_ref()
            .expect("open card")
            .view
            .read(cx);
        (view.card(viewport), viewport, view.is_expanded())
    })
}

fn enable_open_expanded(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    on: bool,
) {
    let patch = jsondoc::parse(&format!(
        r#"{{"preview":{{"quickLookExpanded":{}}}}}"#,
        if on { "true" } else { "false" }
    ))
    .unwrap();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.change_settings(patch, window, cx));
    });
    draw(cx);
}

#[gpui::test]
fn e_expands_and_toggles_back_for_every_quick_look_kind(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let cases = [
        ("photo.png", "image-png"),
        ("clip.mp4", "video-mp4"),
        ("song.ogg", "audio-ogg"),
        ("notes.txt", "text-plain"),
        ("main.rs", "text-x-rust"),
        ("readme.md", "text-markdown"),
        ("book.pdf", "application-pdf"),
        ("pack.zip", "package-x-generic"),
        ("report.docx", "x-office-document"),
        ("budget.xlsx", "x-office-spreadsheet"),
        ("benchy.stl", "model-stl"),
        ("plan.dxf", "image-vnd.dxf"),
        ("page.html", "text-html"),
        ("table.csv", "text-csv"),
        ("Inter-Bold.ttf", "font-x-generic"),
        ("disk.img", "application-octet-stream"),
    ];
    let mut rows = vec![row("alpha", true)];
    rows.extend(cases.iter().map(|(name, icon)| file(name, icon)));
    land(&shell, &mut cx, "/files", rows, 2);

    for (offset, (name, _)) in cases.iter().enumerate() {
        open_row(&shell, &mut cx, offset + 1);
        let (rest, viewport, expanded) = card_bounds(&shell, &mut cx);
        assert!(!expanded, "{name} opens unexpanded by default");
        assert_eq!(
            read(&shell, &mut cx, "previewExpanded", &[]),
            "false",
            "{name}"
        );
        assert!(
            rest.size.width < viewport.width && rest.size.height < viewport.height,
            "{name} unexpanded card is inset: {rest:?} in {viewport:?}"
        );

        press(&mut cx, "e");
        let (full, viewport, expanded) = card_bounds(&shell, &mut cx);
        assert!(expanded, "{name} expands on e");
        assert_eq!(
            read(&shell, &mut cx, "previewExpanded", &[]),
            "true",
            "{name}"
        );
        assert_eq!(
            (
                full.origin.x,
                full.origin.y,
                full.size.width,
                full.size.height
            ),
            (px(0.), px(0.), viewport.width, viewport.height),
            "{name} fills the whole window when expanded"
        );
        if *name == "book.pdf" {
            let View::Pdf(pdf) = mounted_view(&shell, &mut cx) else {
                panic!("PDF view");
            };
            assert!(
                pdf.read_with(&cx, |pdf, _| pdf.viewer.as_ref().unwrap().expanded),
                "PDF viewer flag agrees with expanded card"
            );
        }
        if *name == "report.docx" {
            let View::Office(office) = mounted_view(&shell, &mut cx) else {
                panic!("Office view");
            };
            assert!(
                office.read_with(&cx, |office, cx| {
                    office.pdf.read(cx).viewer.as_ref().unwrap().expanded
                }),
                "Office PDF viewer flag stays synced while pending"
            );
        }

        press(&mut cx, "e");
        let (back, _, expanded) = card_bounds(&shell, &mut cx);
        assert!(!expanded, "{name} collapses on second e");
        assert_eq!(
            read(&shell, &mut cx, "previewExpanded", &[]),
            "false",
            "{name}"
        );
        assert_eq!(back, rest, "{name} returns to its original card rect");

        press(&mut cx, "escape");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "false", "{name}");
        assert_eq!(read(&shell, &mut cx, "previewExpanded", &[]), "", "{name}");
    }
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_expanded_setting_opens_expanded_and_e_toggles_for_that_card(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    cx.simulate_resize(size(px(1200.), px(760.)));
    let cases = [
        ("photo.png", "image-png"),
        ("clip.mp4", "video-mp4"),
        ("notes.txt", "text-plain"),
        ("book.pdf", "application-pdf"),
        ("pack.zip", "package-x-generic"),
        ("benchy.stl", "model-stl"),
    ];
    let mut rows = vec![row("alpha", true)];
    rows.extend(cases.iter().map(|(name, icon)| file(name, icon)));
    land(&shell, &mut cx, "/files", rows.clone(), 2);
    enable_open_expanded(&shell, &mut cx, true);
    land(&shell, &mut cx, "/files", rows, 3);

    for (offset, (name, _)) in cases.iter().enumerate() {
        let starts_before = script.starts.borrow().len();
        open_row(&shell, &mut cx, offset + 1);
        let (full, viewport, expanded) = card_bounds(&shell, &mut cx);
        assert!(expanded, "{name} opens expanded when setting is on");
        assert_eq!(
            read(&shell, &mut cx, "previewExpanded", &[]),
            "true",
            "{name}"
        );
        assert_eq!(
            (
                full.origin.x,
                full.origin.y,
                full.size.width,
                full.size.height
            ),
            (px(0.), px(0.), viewport.width, viewport.height),
            "{name} opens at full window size"
        );
        if *name == "clip.mp4" {
            let req = script.starts.borrow()[starts_before].clone();
            let scale = cx.update(|window, _| window.scale_factor());
            assert_eq!(
                req.box_w,
                (f32::from(viewport.width) * scale) as u32,
                "video opens at full expanded device width with no floating border inset"
            );
        }
        if *name == "book.pdf" {
            let View::Pdf(pdf) = mounted_view(&shell, &mut cx) else {
                panic!("PDF view");
            };
            assert!(
                pdf.read_with(&cx, |pdf, _| pdf.viewer.as_ref().unwrap().expanded),
                "PDF opens with viewer.expanded true"
            );
        }

        // Pressing e toggles back for this card without turning off the setting.
        press(&mut cx, "e");
        let (shrunk, viewport, expanded) = card_bounds(&shell, &mut cx);
        assert!(!expanded, "{name} toggles back on e");
        assert_eq!(
            read(&shell, &mut cx, "previewExpanded", &[]),
            "false",
            "{name}"
        );
        assert!(
            shrunk.size.width < viewport.width && shrunk.size.height < viewport.height,
            "{name} shrinks back inside window"
        );
        let stored = shell.read_with(&cx, |shell, _| {
            shell
                .launch
                .settings
                .data
                .get("preview")
                .and_then(|p| p.get("quickLookExpanded"))
                .and_then(Json::as_bool)
        });
        assert_eq!(
            stored,
            Some(true),
            "e never mutates preview.quickLookExpanded"
        );

        // Closing and reopening starts expanded again.
        press(&mut cx, "escape");
        open_row(&shell, &mut cx, offset + 1);
        let (_, _, reopened) = card_bounds(&shell, &mut cx);
        assert!(reopened, "next Quick Look card opens expanded again");
        press(&mut cx, "escape");
    }
    close(&shell, &mut cx);
}
