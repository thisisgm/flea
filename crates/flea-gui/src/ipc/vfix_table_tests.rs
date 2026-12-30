//! The table reader reports the mounted Markdown table and follows the real horizontal wheel route.
use super::readers3_tests::{open, read};
use crate::g2::{
    doc_preview::markdown::{Laid, Status},
    quick_look_overlay::doc::View,
};
use flea::{
    jsondoc::{self, Json},
    ui_logic_doc_preview::markdown::{
        markdown_layout::{FigureState, Geometry, Item, Metrics},
        Block, Figure, FigureKind, Table,
    },
};
use gpui::{point, px, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext};
use std::sync::Arc;

fn table(cx: &mut TestAppContext, handle: gpui::WindowHandle<crate::window::root::Root>) -> Json {
    cx.run_until_parked_with_frame();
    let reply = read(cx, handle, "previewTable", &[]);
    assert_eq!(reply.code, 0, "{reply:?}");
    jsondoc::parse(&reply.stdout).unwrap()
}

#[gpui::test]
fn vf_readers_table_reports_painted_geometry_and_wheel_position(cx: &mut TestAppContext) {
    let handle = open(cx);
    let doc = crate::g2::doc_preview::render::without_markdown_threads(|| {
        super::reader_port_b_tests::document(cx, handle, "wide.md", "text-markdown")
    });
    let View::Markdown(view) = doc.view else {
        panic!("mounted Markdown");
    };
    view.update(cx, |view, cx| {
        view.doc.seq += 1;
        view.doc.status = Status::Ready;
        view.doc.shown = true;
        view.doc.complete = true;
        cx.notify();
    });
    VisualTestContext::from_window(handle.into(), cx).run_until_parked();
    view.update(cx, |view, cx| {
        let mut parsed = view.doc.parsed.clone();
        parsed.blocks = Arc::new(vec![
            Block::Table(Table {
                head: vec!["Header".into()],
                rows: vec![vec!["Body".into()]],
                ..Default::default()
            }),
            Block::Figure(Figure {
                kind: FigureKind::Mermaid,
                source: "graph TD; A-->B".into(),
                display: true,
            }),
        ]);
        view.doc.take(parsed, true);
        view.doc.status = Status::Ready;
        view.doc.shown = true;
        Arc::make_mut(&mut view.doc.assets)
            .figures
            .insert(0, FigureState::Waiting);
        view.doc.width = (view.frame.0 - 2. * view.tokens.inset_x()).floor();
        let width = (view.doc.width - 5.).max(20.);
        let items = vec![Item::Table {
            key: None,
            x: 0.,
            y: 0.,
            width,
            content: width + 500.,
            height: 60.,
            items: vec![
                Item::Rule {
                    x: 0.,
                    y: 27.,
                    width: width + 500.,
                    wash: true,
                },
                Item::Rule {
                    x: 0.,
                    y: 56.,
                    width: width + 500.,
                    wash: true,
                },
            ],
        }];
        view.doc.laid[0] = Some(Laid {
            geometry: Arc::new(Geometry {
                height: 60.,
                items,
                first_baseline: None,
            }),
            generation: view.doc.generation,
            version: view.doc.version,
        });
        view.doc.retop(&view.tokens.metrics());
        cx.notify();
    });
    VisualTestContext::from_window(handle.into(), cx).run_until_parked();
    let before = table(cx, handle);
    let figures = read(cx, handle, "previewFigures", &[]);
    assert_eq!(figures.code, 0, "{figures:?}");
    assert_eq!(figures.stdout.trim(), "1=working");
    view.update(cx, |view, cx| {
        Arc::make_mut(&mut view.doc.assets)
            .figures
            .insert(0, FigureState::Failed);
        cx.notify();
    });
    let figures = read(cx, handle, "previewFigures", &[]);
    assert_eq!(figures.code, 0, "{figures:?}");
    assert_eq!(figures.stdout.trim(), "1=failed");
    assert_eq!(before, table(cx, handle));
    assert_eq!(before.get("scrollX").and_then(Json::as_f64), Some(0.));
    let rect = |key| {
        before
            .get(key)
            .and_then(Json::as_str)
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse::<f32>().unwrap())
            .collect::<Vec<_>>()
    };
    let frame = rect("view");
    let row = rect("row");
    assert_eq!(frame.len(), 4);
    assert_eq!(row.len(), 4);
    assert!(row[2] > frame[2]);
    VisualTestContext::from_window(handle.into(), cx).simulate_event(ScrollEvent {
        position: point(px(frame[0] + 5.), px(frame[1] + 5.)),
        delta: ScrollDelta::Lines(point(-3., 0.)),
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
        modifiers: Default::default(),
    });
    VisualTestContext::from_window(handle.into(), cx).run_until_parked_with_frame();
    let after = table(cx, handle);
    assert_eq!(after.get("scrollX").and_then(Json::as_f64), Some(288.));
    assert_eq!(before.get("view"), after.get("view"));
    assert_ne!(before.get("row"), after.get("row"));

    let row = view.update(cx, |view, _| {
        view.doc.height = view.frame.1 + 600.;
        Metrics::line(view.tokens.body)
    });
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let position = point(px(frame[0] + 5.), px(frame[1] + 5.));
    for (delta, expected) in [
        (ScrollDelta::Lines(point(0., -3.)), 3. * row),
        (
            ScrollDelta::Pixels(point(px(0.), px(-5.25))),
            3. * row + 5.25,
        ),
    ] {
        visual.simulate_event(ScrollEvent {
            position,
            delta,
            touch_phase: TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
            modifiers: Default::default(),
        });
        assert_eq!(visual.read(|cx| view.read(cx).scroll), expected);
    }
}

#[gpui::test]
fn vfix_table_markdown_source_wheel_moves_by_source_rows(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::markdown::{self, Answer};

    let handle = open(cx);
    let doc = crate::g2::doc_preview::render::without_markdown_threads(|| {
        super::reader_port_b_tests::document(cx, handle, "long.md", "text-markdown")
    });
    let View::Markdown(view) = doc.view else {
        panic!("mounted Markdown");
    };
    view.update(cx, |view, cx| {
        let text: Arc<str> = "Markdown source row\n".repeat(120).into();
        let starts = Arc::new(markdown::line_starts(&text));
        view.doc.seq += 1;
        view.doc.status = Status::Ready;
        view.doc.shown = true;
        view.doc.complete = true;
        view.source.set_text(text, starts.clone());
        view.source.total = starts.len();
        view.source.answer = Answer::Plain;
        view.set_view(markdown::View::Source, cx);
    });

    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.run_until_parked_with_frame();
    let position = visual.debug_bounds("pv1-doc").unwrap().center();
    let line = visual.read(|cx| view.read(cx).source.frame.line);
    assert!(line > 0., "Source rows are laid out");
    let scroll_y = |visual: &VisualTestContext| visual.read(|cx| view.read(cx).source.scroll_y());
    assert_eq!(scroll_y(&visual), 0.);
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -3.)),
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
        modifiers: Default::default(),
    });
    let after_notch = scroll_y(&visual);
    assert_eq!(after_notch, 3. * line, "Source wheel detent");
    visual.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-5.25))),
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
        modifiers: Default::default(),
    });
    assert_eq!(scroll_y(&visual) - after_notch, 5.25, "Source touchpad");
}
