use super::*;
use crate::g2::doc_preview::selection::tests::mounted::{file, run};
use gpui::{Entity, VisualTestContext, WindowVisibility};
use std::cell::RefCell;

#[derive(Clone, Default)]
struct Host(Rc<RefCell<Vec<font::Ask>>>);
impl FontHost for Host {
    fn font_look(&self, ask: &font::Ask) {
        self.0.borrow_mut().push(ask.clone());
    }
}

fn mount(test: impl FnOnce(Entity<FontView>, Host, &mut VisualTestContext)) {
    let host = Host::default();
    let wire = host.clone();
    run(
        |window, cx| {
            window.activate_window();
            let theme = crate::palette::Theme::default();
            let face = crate::list::Typeface::omarchy_default();
            let mut view = FontView::new(
                Theme::for_face(theme.foreground, theme.surface, theme.muted, &face, cx),
                (&face).into(),
                crate::row::marks::Mark::File.svg(),
                cx,
            );
            view.set_host(Some(Box::new(wire)));
            view.set_inks(theme.code_inks);
            view.set_catalog(Arc::new(crate::test_catalogs::english()), cx);
            view.set_subject("/files/Mono.ttf", 2300, cx);
            view.set_active(true, cx);
            view
        },
        |view, cx| {
            assert_eq!(host.0.borrow().len(), 1);
            test(view, host, cx);
        },
    );
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn land(view: &Entity<FontView>, host: &Host, cx: &mut VisualTestContext) {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 128, 26);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 128 * 26 * 4])
        .unwrap();
    let (_fd, path) = file(&png);
    let ask = host.0.borrow().last().unwrap().clone();
    let id = ask.id;
    let count = if ask.code {
        font::MORE_EXAMPLES
    } else {
        font::FIRST_SHEET_FILES
    };
    view.update(cx, |view, cx| {
        assert!(view.owns(id));
        view.answered(
            Reply {
                id,
                revision: Some("original".into()),
                family: "Mono".into(),
                style: "Regular".into(),
                files: vec![path; count],
                ..Default::default()
            },
            cx,
        );
    });
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.drawn() && !view.owns(id)));
}

// An absolutely positioned layer must start at the sheet's origin, not after it.
fn assert_visible_example(view: &Entity<FontView>, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds("font-code-layer")
        .expect("painted code layer");
    cx.update(|window, cx| {
        let view = view.read(cx);
        assert_eq!(
            bounds,
            Bounds::new(Default::default(), window.viewport_size())
        );
        let (band, frame) = view.example_band().unwrap();
        assert_eq!(bounds.intersect(&band), band);
        let image = &view.examples.images[view.examples.index].0;
        assert!(window.has_image_frame_atlas_entry(image.id, frame));
        let (clip, text) = view.editor_text(band, image, frame, window);
        assert!(
            clip.top() > band.top() + view.metrics.caption,
            "room for the filename"
        );
        assert!(text.top() >= clip.top());
        assert!(clip.left() > band.left() + view.metrics.caption);
        assert_eq!(text.left(), window.pixel_snap(clip.left()));
        assert!(text.right() < band.right());
    });
}

#[test]
fn seven_plain_sheet_rows_are_not_decoded_as_seven_packed_examples() {
    mount(|view, host, cx| {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 8, 11);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[255; 8 * 11 * 4])
            .unwrap();
        let (_fd, path) = file(&png);
        let id = host.0.borrow()[0].id;
        view.update(cx, |view, cx| {
            view.answered(
                Reply {
                    id,
                    files: vec![path; font::SPECIMEN_LINES],
                    ..Default::default()
                },
                cx,
            );
        });
        draw(cx);
        view.read_with(cx, |view, _| {
            assert!(view.drawn());
            assert!(!view.examples.available());
            assert!(view.example_band().is_none());
        });
    });
}

#[test]
fn font_code_arrives_with_the_sheet_and_rotates_without_new_requests() {
    mount(|view, host, cx| {
        land(&view, &host, cx);
        assert_visible_example(&view, cx);
        let facts = view.read_with(cx, |view, _| view.placed.as_ref().unwrap().1.facts);
        assert_eq!(host.0.borrow().len(), 1);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        {
            let requests = host.0.borrow();
            assert_eq!(requests.len(), 2);
            assert_eq!(requests[0].inks, requests[1].inks);
            assert!(!requests[0].code && requests[1].code);
            assert_eq!(
                requests[1].inks,
                Some(crate::palette::Theme::default().code_inks.map(hex))
            );
            assert_ne!(requests[0].id, requests[1].id);
        }
        land(&view, &host, cx);
        assert_visible_example(&view, cx);
        for step in 1..=font::EXAMPLES.len() {
            cx.executor().advance_clock(INTERVAL);
            draw(cx);
            view.read_with(cx, |view, _| {
                assert_eq!(view.examples.index, step % font::EXAMPLES.len());
                assert_eq!(view.placed.as_ref().unwrap().1.facts, facts);
                assert_eq!(view.examples.images.len(), font::EXAMPLES.len());
                assert_eq!(view.decoded, 1, "rotation cannot replace the sheet");
            });
            cx.executor().advance_clock(SLIDE);
            draw(cx);
            assert_visible_example(&view, cx);
        }
        assert_eq!(host.0.borrow().len(), 2);
    });
}

#[test]
fn font_hidden_and_reduced_motion_do_not_run_a_clock() {
    mount(|view, host, cx| {
        land(&view, &host, cx);
        view.update(cx, |view, cx| view.set_visible(false, cx));
        cx.executor().advance_clock(INTERVAL);
        draw(cx);
        assert_eq!(host.0.borrow().len(), 1, "covered before settling");
        view.update(cx, |view, cx| view.set_visible(true, cx));
        cx.update(|_, cx| cx.set_reduce_motion(true));
        draw(cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        land(&view, &host, cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.examples.images.len(), font::EXAMPLES.len());
            assert!(view.examples.timer.is_none());
        });
        cx.update(|_, cx| cx.set_reduce_motion(false));
        draw(cx);
        assert!(view.read_with(cx, |view, _| view.examples.timer.is_some()));
        cx.simulate_visibility_change(WindowVisibility::Hidden);
        cx.executor().advance_clock(INTERVAL);
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(view.examples.timer.is_none());
            assert_eq!(view.examples.index, 0);
        });
        cx.simulate_visibility_change(WindowVisibility::Visible);
        draw(cx);
        assert!(view.read_with(cx, |view, _| view.examples.timer.is_some()));
        cx.deactivate_window();
        cx.executor().advance_clock(INTERVAL);
        draw(cx);
        view.read_with(cx, |view, _| {
            assert!(view.examples.timer.is_none());
            assert_eq!(view.examples.index, 0);
        });
        cx.update(|window, _| window.activate_window());
        draw(cx);
        assert!(view.read_with(cx, |view, _| view.examples.timer.is_some()));
        view.update(cx, |view, cx| view.set_active(false, cx));
        assert!(view.read_with(cx, |view, _| view.examples.timer.is_none()));
    });
}

#[test]
fn code_from_a_same_path_replacement_never_joins_the_old_sheet() {
    mount(|view, host, cx| {
        land(&view, &host, cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        let id = host.0.borrow()[1].id;
        view.update(cx, |view, cx| {
            let mut changed = view.page.look.as_ref().unwrap().reply.clone();
            changed.id = id;
            changed.revision = Some("replacement".into());
            changed.files.truncate(font::MORE_EXAMPLES);
            assert!(view.owns(id));
            view.answered(changed, cx);
            assert!(
                view.examples.batch == Batch::Static,
                "reject before decoding"
            );
            assert!(view.decode.is_none());
            assert!(view.drawn());
            assert!(!view.owns(id));
        });
        draw(cx);
        assert_visible_example(&view, cx);
    });
}

#[test]
fn font_code_failure_and_superseded_replies_keep_the_current_sheet() {
    mount(|view, host, cx| {
        land(&view, &host, cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        let obsolete = host.0.borrow()[1].id;
        view.update(cx, |view, cx| {
            let mut changed = view.theme.clone();
            changed.foreground = "#556677".into();
            view.set_theme(changed, cx);
        });
        draw(cx);
        assert!(!view.read_with(cx, |view, _| view.owns(obsolete)));
        land(&view, &host, cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        assert_eq!(host.0.borrow().len(), 4);
        view.update(cx, |view, cx| {
            let id = host.0.borrow()[3].id;
            assert!(view.owns(id));
            view.answered(
                Reply {
                    id,
                    err: Some("render failed".into()),
                    ..Default::default()
                },
                cx,
            );
            assert!(!view.owns(id));
        });
        draw(cx);
        cx.executor().advance_clock(INTERVAL);
        draw(cx);
        assert_eq!(
            host.0.borrow().len(),
            4,
            "a refused example must not retry every frame"
        );
        view.read_with(cx, |view, _| {
            assert!(view.drawn());
            assert!(view.refusal().is_none());
            assert!(view.example_band().is_some());
        });
    });
}

#[test]
fn font_replaces_sheet_and_code_together_for_new_syntax_inks_and_releases_old_atlas_entries() {
    mount(|view, host, cx| {
        land(&view, &host, cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        land(&view, &host, cx);
        assert_visible_example(&view, cx);
        let (sheet, first, frame) = view.read_with(cx, |view, _| {
            (
                view.shown.as_ref().unwrap().images[0].0.id,
                view.examples.images[0].0.id,
                view.placed.as_ref().unwrap().1.variant,
            )
        });
        cx.executor().advance_clock(INTERVAL);
        draw(cx);
        cx.executor().advance_clock(SLIDE);
        draw(cx);
        assert_visible_example(&view, cx);
        let second = view.read_with(cx, |view, _| view.examples.images[1].0.id);
        let mut inks = crate::palette::Theme::default().code_inks;
        inks.swap(0, 1);
        let restyle = |view: &mut FontView, cx: &mut Context<FontView>| {
            view.restyle(view.theme.clone(), view.metrics.clone(), inks, cx)
        };
        view.update(cx, restyle);
        draw(cx);
        cx.update(|window, _| {
            assert!(window.has_image_frame_atlas_entry(sheet, 0));
            assert!(window.has_image_frame_atlas_entry(second, frame));
        });
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        assert_eq!(host.0.borrow().len(), 3);
        assert_eq!(host.0.borrow()[2].inks, Some(inks.map(hex)));
        land(&view, &host, cx);
        cx.update(|window, _| {
            assert!(!window.has_image_frame_atlas_entry(sheet, 0));
            assert!(!window.has_image_frame_atlas_entry(first, frame));
            assert!(!window.has_image_frame_atlas_entry(second, frame));
        });
        let new_first = view.read_with(cx, |view, _| view.examples.images[0].0.id);
        view.update(cx, restyle);
        draw(cx);
        cx.executor().advance_clock(SETTLE);
        draw(cx);
        assert_eq!(host.0.borrow().len(), 4, "only the follow-up batch");
        assert!(host.0.borrow()[3].code);
        assert_visible_example(&view, cx);

        view.update(cx, |view, cx| view.set_subject("/files/Mono.ttf", 4800, cx));
        draw(cx);
        assert_eq!(host.0.borrow().len(), 5);
        assert!(!host.0.borrow()[4].code, "new sheet first");
        cx.update(|window, cx| {
            assert!(!window.has_image_frame_atlas_entry(sheet, 0));
            assert!(!window.has_image_frame_atlas_entry(new_first, frame));
            let view = view.read(cx);
            assert!(!view.drawn());
            assert!(view.examples.timer.is_none());
            assert!(view.facts_text().is_none());
        });
    });
}
