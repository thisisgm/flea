//! A tall preview keeps its name and whole facts inside the column at every window height (P11).
use super::previewtypes_tests::{answer, ask, field, file, local, meta, open_at, pump, thumbed};
use crate::window::u07_tests::read;
use gpui::{px, size, Bounds, Pixels, TestAppContext, VisualTestContext};

#[path = "lang_polish_tests.rs"]
mod lang_polish_tests;

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The bottom edge of an IPC rect "x y w h".
fn bottom(rect: &str) -> f32 {
    let n: Vec<f32> = rect
        .split(' ')
        .map(|n| n.parse().unwrap_or_else(|_| panic!("a rect, not {rect:?}")))
        .collect();
    n[1] + n[3]
}

fn assert_fits(shell: &gpui::Entity<crate::state::Shell>, cx: &mut VisualTestContext, at: &str) {
    let column = bounds(cx, "column-preview");
    let name = bounds(cx, "column-preview-name");
    let facts = bounds(cx, "column-preview-facts");
    let frame = bottom(&read(shell, cx, "columnFrameRect", &[]));
    let (column_bottom, name_top) = (f32::from(column.bottom()), f32::from(name.top()));
    let (name_bottom, facts_top) = (f32::from(name.bottom()), f32::from(facts.top()));
    let facts_bottom = f32::from(facts.bottom());
    assert!(
        frame <= name_top + 0.5,
        "{at}: the frame ends above the name: {frame} > {name_top}"
    );
    assert!(
        name_bottom <= facts_top + 0.5,
        "{at}: the facts sit under the name: {name_bottom} > {facts_top}"
    );
    let pad = shell.read_with(cx, |shell, cx| {
        let face = shell
            .selection_preview(0)
            .expect("the column is mounted")
            .read(cx)
            .face
            .clone();
        crate::list::Metrics::for_typeface(&face).pad
    });
    assert!(
        facts_bottom <= column_bottom - pad + 0.5,
        "{at}: the whole facts line keeps the column's bottom margin {pad}: {facts_bottom} vs {column_bottom}"
    );
}

#[gpui::test]
fn a_code_preview_keeps_its_name_and_facts_inside_the_column_at_every_height(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open_at(cx, "/files", Some(14.));
    let rows = vec![file(
        "code-rs.rs",
        "text-x-rust",
        "Rust source code",
        0o100644,
    )];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &lines, r#","lines":3"#);
    let code = ask(&lines, "code").to_owned();
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"styled","first":1,"total":3,"lines":[[5,"fn",0," a()"],[0,"}}"],[]]}}"#,
            field(&code, "token")
        ),
    );
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "code");
    // Compact facts first, then the full table that i turns on.
    for facts in ["compact", "full"] {
        for (w, h) in [(1500., 1013.), (2400., 1300.), (1100., 480.), (900., 360.)] {
            cx.simulate_resize(size(px(w), px(h)));
            pump(&mut cx);
            assert_fits(&shell, &mut cx, &format!("{facts} {w}x{h}"));
            if facts == "compact" && w > 900. {
                let line = bounds(&mut cx, "column-preview-facts").size.height;
                assert_eq!(
                    f32::from(line),
                    18.,
                    "the board's compact facts line is 18 px"
                );
            }
        }
        cx.simulate_keystrokes("i->i");
        pump(&mut cx);
    }
}

/// A wide, short window gives the 16:10 frame only the height the name and facts leave it.
#[gpui::test]
fn a_video_preview_keeps_its_name_and_facts_inside_a_short_wide_column(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_at(cx, "/files", Some(14.));
    let rows = vec![file("clip.webm", "video-webm", "WebM video", 0o100644)];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &lines, r#","w":640,"h":360,"ms":4000"#);
    thumbed(&shell, &mut cx, &lines, 0, "");
    for (w, h, capped) in [
        (2560., 600., true),
        (1500., 420., true),
        (1280., 1013., false),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        pump(&mut cx);
        assert_fits(&shell, &mut cx, &format!("{w}x{h}"));
        let frame: Vec<f32> = read(&shell, &mut cx, "columnFrameRect", &[])
            .split(' ')
            .map(|side| side.parse().unwrap())
            .collect();
        let aspect = (frame[2] * 10. / 16.).round();
        assert_eq!(frame[3] < aspect - 1., capped, "{w}x{h}: {frame:?}");
        if let Some(strip) = cx.debug_bounds("column-preview-transport") {
            assert_eq!(
                f32::from(strip.size.height),
                crate::g2::media_preview::ink::size::STRIP,
                "{w}x{h}: transport strip must keep its full height"
            );
        }
    }
}

/// cols-preview-video.html at text 14: 18 px rows 21 px apart, values at the 71 px label column, no play mark on the frame.
#[gpui::test]
fn video_facts_take_the_board_pitch_and_the_frame_draws_no_play_mark(cx: &mut TestAppContext) {
    use crate::g2::media_preview::view::Picture;
    let (shell, mut cx) = open_at(cx, "/files", Some(14.));
    let rows = vec![file("clip.webm", "video-webm", "WebM video", 0o100644)];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &lines, r#","w":640,"h":360,"ms":4000"#);
    thumbed(&shell, &mut cx, &lines, 0, "");
    cx.simulate_resize(size(px(1500.), px(1013.)));
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "video");
    let count = read(&shell, &mut cx, "previewFacts", &[])
        .split('|')
        .count();
    assert!(count >= 5, "Kind, Size, Modified, Duration and Pixels");
    const ROWS: [&str; 5] = [
        "column-preview-fact-0",
        "column-preview-fact-1",
        "column-preview-fact-2",
        "column-preview-fact-3",
        "column-preview-fact-4",
    ];
    let tops: Vec<f32> = ROWS
        .iter()
        .map(|row| f32::from(bounds(&mut cx, row).top()))
        .collect();
    for (row, pair) in ROWS.iter().zip(tops.windows(2)) {
        assert_eq!(
            f32::from(bounds(&mut cx, row).size.height),
            18.,
            "{row} is 18 px tall"
        );
        assert_eq!(
            pair[1] - pair[0],
            21.,
            "fact rows are 21 px apart: {tops:?}"
        );
    }
    let label = f32::from(bounds(&mut cx, "column-preview-value-0").left())
        - f32::from(bounds(&mut cx, ROWS[0]).left());
    assert_eq!(label, 71., "values start at the board's 71 px label column");
    let name = bounds(&mut cx, "column-preview-name");
    assert_eq!(
        f32::from(name.size.height),
        20.,
        "the name is the board's 20 px line"
    );
    let poster = Picture::Video {
        frame: None,
        poster: true,
    };
    assert_eq!(
        crate::window::selection_preview::render::column_picture(poster),
        Picture::Video {
            frame: None,
            poster: false
        },
        "the column frame carries no play mark"
    );
}

/// Tamil's Modified is wider than the board's label column: the column widens to hold the widest label whole, and every value starts at one x.
#[gpui::test]
fn a_label_wider_than_the_board_column_widens_it_to_hold_that_label(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_at(cx, "/files", Some(14.));
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window/dispatch/fixtures/tamil");
    let tamil = flea::i18n::I18n::load(flea::i18n::Paths {
        omarchy: base.clone(),
        language_file: base.join("language"),
        catalogs: vec![base],
    });
    shell.update(&mut cx, |shell, cx| {
        let catalog = std::sync::Arc::new(tamil);
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: 2,
                catalog,
            },
            cx,
        )
    });
    let rows = vec![file("clip.webm", "video-webm", "WebM video", 0o100644)];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &lines, r#","w":640,"h":360,"ms":4000"#);
    thumbed(&shell, &mut cx, &lines, 0, "");
    cx.simulate_resize(size(px(1500.), px(1013.)));
    pump(&mut cx);
    let facts = read(&shell, &mut cx, "previewFacts", &[]);
    let labels: Vec<String> = facts
        .split('|')
        .filter_map(|fact| fact.split_once('=').map(|(label, _)| label.to_owned()))
        .collect();
    let (face, board) = shell.read_with(&cx, |shell, cx| {
        let preview = shell
            .selection_preview(0)
            .expect("the column is mounted")
            .read(cx);
        (
            preview.face.clone(),
            preview
                .fact_grid(crate::window::selection_preview::Kind::Video)
                .1,
        )
    });
    let widest = cx.update(|window, _| {
        let measure = |label: &String| {
            let font = face.font.clone();
            crate::g2::status_feedback::caption::measure(
                label.clone().into(),
                font,
                face.caption,
                px(0.),
                window,
            )
        };
        labels.iter().map(measure).fold(0., f32::max)
    });
    assert!(
        widest > board,
        "{facts}: a Tamil label passes the board's {board} px column, so this test proves something"
    );
    const ROWS: [(&str, &str); 5] = [
        ("column-preview-fact-0", "column-preview-value-0"),
        ("column-preview-fact-1", "column-preview-value-1"),
        ("column-preview-fact-2", "column-preview-value-2"),
        ("column-preview-fact-3", "column-preview-value-3"),
        ("column-preview-fact-4", "column-preview-value-4"),
    ];
    let start = f32::from(bounds(&mut cx, ROWS[0].1).left() - bounds(&mut cx, ROWS[0].0).left());
    assert!(
        start >= widest,
        "the label column {start} holds the widest label {widest}"
    );
    for (row, value) in ROWS {
        let (row, value) = (bounds(&mut cx, row), bounds(&mut cx, value));
        assert_eq!(
            f32::from(value.left() - row.left()),
            start,
            "every value starts at one x"
        );
    }
}

/// The shipped mounted preview reserves an explicit gap for Points at, scaled text, and narrow tables without board overriding half-width.
#[gpui::test]
fn mounted_preview_facts_keep_clear_gap_for_points_at_scaled_and_narrow_tables(
    cx: &mut TestAppContext,
) {
    // 1. Symlink "Points at" -> "File" at default text 14 keeps >= 12 px clearance and whole label.
    let (shell, mut cx) = open_at(cx, "/files", Some(14.));
    let mut link = file("photo-link", "text-x-generic", "Symbolic link", 0o120777);
    link.link = Some("/elsewhere/photo.png".into());
    super::test_shell::land(&shell, &mut cx, "/files", vec![link], 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(
        &shell,
        &mut cx,
        &lines,
        r#","target":"/elsewhere/photo.png""#,
    );
    thumbed(&shell, &mut cx, &lines, 0, "");
    cx.simulate_resize(size(px(1500.), px(900.)));
    pump(&mut cx);
    assert!(read(&shell, &mut cx, "previewFacts", &[]).contains("Points at=File|"));
    let face = shell.read_with(&cx, |shell, cx| {
        shell.selection_preview(0).unwrap().read(cx).face.clone()
    });
    let points_px = cx.update(|window, _| {
        crate::g2::status_feedback::caption::measure(
            "Points at".into(),
            face.font,
            face.caption,
            px(0.),
            window,
        )
    });
    const LINK_ROWS: [(&str, &str); 4] = [
        ("column-preview-label-0", "column-preview-value-0"),
        ("column-preview-label-1", "column-preview-value-1"),
        ("column-preview-label-2", "column-preview-value-2"),
        ("column-preview-label-3", "column-preview-value-3"),
    ];
    for (label_sel, value_sel) in LINK_ROWS {
        let (label, value) = (bounds(&mut cx, label_sel), bounds(&mut cx, value_sel));
        let gap = f32::from(value.left() - label.right());
        assert!(gap >= 12., "{label_sel}: gap {gap} < 12");
        let w = f32::from(label.size.width);
        assert!(w >= points_px, "{label_sel}: label {w} < {points_px}");
    }

    // 2. Narrow table (table < 2 * board) caps at half the table and keeps strictly positive clearance.
    let (narrow_label, narrow_gap) = cx.update(|window, cx| {
        let preview = shell.read(cx).selection_preview(0).unwrap().read(cx);
        preview.label_column(
            crate::window::selection_preview::Kind::Symlink,
            &[("A very long localized label".into(), "File".into())],
            100.,
            window,
        )
    });
    assert_eq!(narrow_label + narrow_gap, 50., "half-table cap holds");
    assert!(narrow_gap > 0., "narrow table keeps gap: {narrow_gap}");
    cx.update(|window, _| window.remove_window());

    // 3. Scaled text (20 px) with Tamil long labels keeps scaled positive clearance on mounted preview.
    let (shell, mut cx) = open_at(&mut cx, "/files", Some(14.));
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window/dispatch/fixtures/tamil");
    let tamil = flea::i18n::I18n::load(flea::i18n::Paths {
        omarchy: base.clone(),
        language_file: base.join("language"),
        catalogs: vec![base],
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let patch = flea::jsondoc::parse(r#"{"display":{"textSize":{"mode":20}}}"#).unwrap();
            shell.change_settings(patch, window, cx);
            let locale = crate::window::locale::Snapshot {
                revision: 2,
                catalog: std::sync::Arc::new(tamil),
            };
            shell.apply_locale(locale, cx);
        });
    });
    let rows = vec![file("clip.webm", "video-webm", "WebM video", 0o100644)];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &lines, r#","w":640,"h":360,"ms":4000"#);
    thumbed(&shell, &mut cx, &lines, 0, "");
    cx.simulate_resize(size(px(1500.), px(1013.)));
    pump(&mut cx);
    let row0 = bounds(&mut cx, "column-preview-fact-0");
    let (label0, value0) = (
        bounds(&mut cx, "column-preview-label-0"),
        bounds(&mut cx, "column-preview-value-0"),
    );
    let gap = f32::from(value0.left() - label0.right());
    assert!(gap > 12., "scaled text widens the gap: {gap}");
    assert!(
        f32::from(value0.left() - row0.left()) <= (f32::from(row0.size.width) / 2.).floor(),
        "scaled long label stays within half the table"
    );
}

#[path = "previewtypes_fit_tests_frame_insets.rs"]
mod frame_insets;
