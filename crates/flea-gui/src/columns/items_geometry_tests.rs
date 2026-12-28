//! Deterministic Columns geometry tests for Flea #533 item-count width reservation.
use super::{cells_in, name_budget_in, GAP, SIZE_W};
use crate::columns::paint::TrackPaint;
use crate::list::bench::{bench_typeface, english, held, open, real_cx};
use crate::row::format::Words;
use flea::ui_logic_settings_pages::FolderSize;
use std::rc::Rc;

fn shape_width(font: &gpui::Font, size: gpui::Pixels, text: &str, window: &gpui::Window) -> f32 {
    let run = gpui::TextRun {
        len: text.len(),
        font: font.clone(),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .layout_line(text, size, &[run], None)
            .width,
    )
}

#[test]
fn columns_items_mode_reserves_derived_width_with_positive_gap_beside_long_filename() {
    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let face = bench_typeface();
            let mut paint = TrackPaint::new(face.clone());
            let words = Rc::new(Words::from_catalog(&english()));
            assert_eq!(paint.size_width(FolderSize::Size, &words, window), SIZE_W);
            let items_w = paint.size_width(FolderSize::Items, &words, window);
            assert!(items_w > SIZE_W, "items mode must reserve wider than {SIZE_W}, got {items_w}");

            let body_adv = f32::from(paint.body_advance(window));
            let metrics = crate::list::Metrics::for_typeface(&face);
            let long_name = "Quarterly_Engineering_Dataset_Frames_Archive_2026_Final";
            let count_label = "12,345 items";
            let count_px = shape_width(&face.font, face.caption, count_label, window);

            for chevron in [false, true] {
                let size_cells = cells_in(360., &metrics, true, chevron, SIZE_W);
                let items_cells = cells_in(360., &metrics, true, chevron, items_w);
                assert!(
                    (size_cells.clip_x() - items_cells.clip_x() - (items_w - SIZE_W)).abs() < 0.01
                );
                let budget = name_budget_in(360., &metrics, true, chevron, items_w, body_adv);
                let (fitted, _, _) = crate::row::fitted_shaped(
                    long_name,
                    budget,
                    body_adv,
                    |cells| (crate::row::filename::middle_elide(long_name, cells, false), ()),
                    |text| (shape_width(&face.font, face.body, text, window), ()),
                );
                let name_right_px =
                    items_cells.name_x + shape_width(&face.font, face.body, &fitted, window);
                let size_left_px = items_cells.size_right.unwrap() - count_px;
                assert!(
                    size_left_px - name_right_px >= GAP - 0.5,
                    "overlap/tight gap (chevron={chevron}): name_right={name_right_px}, size_left={size_left_px}, items_w={items_w}"
                );
            }

            let de_words = Rc::new(Words::from_catalog(&crate::row::fit_tests::catalog("de")));
            let de_w = paint.size_width(FolderSize::Items, &de_words, window);
            let de_label = de_words.items.format(&de_words.locale, 12_345);
            let de_px = shape_width(&face.font, face.caption, &de_label, window);
            assert!(de_w >= de_px, "de width {de_w} must hold {de_label} ({de_px} px)");
            let de_cells = cells_in(360., &metrics, true, true, de_w);
            let de_budget = name_budget_in(360., &metrics, true, true, de_w, body_adv);
            let (fitted, _, _) = crate::row::fitted_shaped(
                long_name,
                de_budget,
                body_adv,
                |cells| (crate::row::filename::middle_elide(long_name, cells, false), ()),
                |text| (shape_width(&face.font, face.body, text, window), ()),
            );
            let name_right_px =
                de_cells.name_x + shape_width(&face.font, face.body, &fitted, window);
            let size_left_px = de_cells.size_right.unwrap() - de_px;
            assert!(size_left_px - name_right_px >= GAP - 0.5);
        })
        .unwrap();
}

#[test]
fn columns_items_mode_drops_the_word_then_elides_with_zero_overlap_and_preserves_five_digit() {
    use crate::columns::cache::{Row, Shaping, TrackCache};
    use crate::navigation::sort::Size;
    use flea::protocol::RowFacts;

    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let face = bench_typeface();
            let mut paint = TrackPaint::new(face.clone());
            let words = Rc::new(Words::from_catalog(&english()));
            let items_w = paint.size_width(FolderSize::Items, &words, window);
            let body_adv = f32::from(paint.body_advance(window));
            let metrics = crate::list::Metrics::for_typeface(&face);
            let track_w = 360.;

            let raw_7 = "1,234,567 items";
            let raw_7_px = shape_width(&face.font, face.caption, raw_7, window);
            assert!(
                raw_7_px > items_w,
                "7-digit count ({raw_7_px} px) must exceed 5-digit reservation ({items_w} px) to prove bounding"
            );

            let shaping = Shaping {
                font: face.font.clone(),
                body: face.body,
                caption: face.caption,
                plain_cells: name_budget_in(track_w, &metrics, true, false, items_w, body_adv),
                chevron_cells: name_budget_in(track_w, &metrics, true, true, items_w, body_adv),
                clip_cells: 0,
                size: true,
                size_fit_limit: Some(items_w),
                languages: false,
                scale: 1.,
                words: Rc::clone(&words),
                locating: false,
                query: "".into(),
                jump_matches: None,
            };
            let facts = RowFacts {
                name: "Quarterly_Engineering_Dataset_Frames_Archive_2026_Final".into(),
                dir: true,
                ..RowFacts::default()
            };
            let mut cache = TrackCache::default();
            cache.begin(&shaping, 4);

            // Normal 5-digit count stays untouched (zero visual change for <=5-digit labels).
            let normal = cache.get(
                0,
                Row::Listing(&facts),
                false,
                Some(Size::items(12_345, false)),
                &shaping,
                window,
            );
            assert_eq!(normal.size_label, "12,345 items");

            // A count too wide with its word draws the number alone.
            let million = cache.get(
                2,
                Row::Listing(&facts),
                false,
                Some(Size::items(1_234_567, false)),
                &shaping,
                window,
            );
            assert_eq!(million.size_label, "1,234,567");

            // A number wider than items_w is right-elided with zero overlap against the long filename.
            let huge = cache.get(
                1,
                Row::Listing(&facts),
                false,
                Some(Size::items(123_456_789_012, false)),
                &shaping,
                window,
            );
            assert!(
                huge.size_label.ends_with('\u{2026}'),
                "expected a 12-digit count to elide, got {:?}",
                huge.size_label
            );
            let size_run = huge.size.as_ref().expect("size glyph run");
            let drawn_size_w = f32::from(size_run.line().width);
            assert!(
                drawn_size_w <= items_w + crate::row::FIT_SLACK,
                "elided 12-digit count ({drawn_size_w} px) exceeded reserved items_w ({items_w} px)"
            );
            for chevron in [false, true] {
                let cells = cells_in(track_w, &metrics, true, chevron, items_w);
                let name_right_px =
                    cells.name_x + f32::from(huge.name(chevron).line().width);
                let size_left_px = cells.size_right.unwrap() - drawn_size_w;
                assert!(
                    size_left_px - name_right_px >= GAP - 0.5,
                    "12-digit count overlapped filename (chevron={chevron}): name_right={name_right_px}, size_left={size_left_px}, drawn_size_w={drawn_size_w}, items_w={items_w}"
                );
            }
        })
        .unwrap();
}

#[test]
fn columns_size_mode_keeps_byte_sizes_whole_at_text_size_20_while_items_mode_drops_the_word() {
    use crate::columns::{
        element::TrackElement,
        geometry::Slot,
        paint::{Focus, FolderSizes},
        tracks::{TrackRows, TrackState, TrackView},
    };
    use crate::list::Typeface;
    use crate::navigation::sort::Size;
    use flea::protocol::RowFacts;
    use gpui::{div, prelude::*, px, size, Context, Window};
    use std::cell::RefCell;

    struct StaticSizes(Vec<Option<Size>>);
    impl FolderSizes for StaticSizes {
        fn size_for(&self, row: usize) -> Option<Size> {
            self.0.get(row).copied().flatten()
        }
    }

    struct Track {
        views: Rc<[TrackView]>,
        held: Rc<crate::pane::Held>,
        focus: Rc<Focus>,
        paint: Rc<RefCell<TrackPaint>>,
        words: Rc<Words>,
        sizes: Rc<dyn FolderSizes>,
        mode: FolderSize,
    }

    impl Render for Track {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                TrackElement::new(
                    self.views.clone(),
                    0,
                    Some(self.held.clone()),
                    self.focus.clone(),
                    0.,
                    None,
                    self.paint.clone(),
                    self.words.clone(),
                )
                .with_languages(false)
                .with_sizes(self.sizes.clone())
                .with_folder_size(self.mode),
            )
        }
    }

    let face20 = Typeface::omarchy_default().at_base(20);
    let words = Rc::new(Words::from_catalog(&english()));
    let rows = held(vec![
        RowFacts {
            name: "small.bin".into(),
            size: 12_300,
            ..RowFacts::default()
        },
        RowFacts {
            name: "medium.bin".into(),
            size: 123_400_000,
            ..RowFacts::default()
        },
        RowFacts {
            name: "large.bin".into(),
            size: 123_400_000_000,
            ..RowFacts::default()
        },
        RowFacts {
            name: "archive_dir".into(),
            dir: true,
            ..RowFacts::default()
        },
        RowFacts {
            name: "huge_dir".into(),
            dir: true,
            ..RowFacts::default()
        },
    ]);
    let track_width = 520.;
    let views: Rc<[TrackView]> = vec![TrackView {
        slot: Slot::Active,
        x: 0.,
        width: track_width,
        path: "/docs".into(),
        rows: TrackRows::Listing,
        dim: false,
        lifted: None,
        lifted_at: None,
        divider: false,
        state: TrackState::Rows,
        enabled: true,
    }]
    .into();

    let mut cx = real_cx();
    let paint = Rc::new(RefCell::new(TrackPaint::new(face20.clone())));
    let size_walks: Rc<dyn FolderSizes> = Rc::new(StaticSizes(vec![
        None,
        None,
        None,
        Some(Size::bytes(123_400_000, true)),
        Some(Size::bytes(123_400_000_000, false)),
    ]));
    let window = cx.open_window(size(px(track_width), px(260.)), |_, _| Track {
        views: views.clone(),
        held: rows.clone(),
        focus: Rc::default(),
        paint: paint.clone(),
        words: words.clone(),
        sizes: size_walks,
        mode: FolderSize::Size,
    });
    cx.update_window(window.into(), |_, window, cx| {
        let mb_px = shape_width(&face20.font, face20.caption, "123.4 MB", window);
        let gb_px = shape_width(&face20.font, face20.caption, "123.4 GB", window);
        let mono20 = bench_typeface().at_base(20);
        let mono_gb_px = shape_width(&mono20.font, mono20.caption, "12.3 GB", window);
        assert!(
            mb_px > SIZE_W && gb_px > SIZE_W && mono_gb_px > SIZE_W,
            "at text size 20 byte labels ({mb_px} px, {gb_px} px, mono {mono_gb_px} px) must exceed SIZE_W ({SIZE_W} px)"
        );
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();

    // Default Size mode must leave every byte size label untouched at text size 20.
    {
        let drawn = paint.borrow();
        let expected_small = words.locale.format_size(12_300);
        let expected_med = words.locale.format_size(123_400_000);
        let expected_large = words.locale.format_size(123_400_000_000);
        let expected_partial = format!(">{expected_med}");
        for (idx, expected) in [
            (0, expected_small.as_str()),
            (1, expected_med.as_str()),
            (2, expected_large.as_str()),
            (3, expected_partial.as_str()),
            (4, expected_large.as_str()),
        ] {
            let label = &drawn.prepared(idx).expect("prepared row").size_label;
            assert_eq!(
                label, expected,
                "default Size mode must not truncate byte size at text size 20 (row {idx})"
            );
            assert!(
                !label.contains('\u{2026}'),
                "unexpected ellipsis in Size mode label {label:?}"
            );
        }
    }

    // Switching to Items mode at text size 20 draws a 7-digit count as its number alone
    // while keeping 5-digit counts and file byte sizes whole.
    let item_walks: Rc<dyn FolderSizes> = Rc::new(StaticSizes(vec![
        None,
        None,
        None,
        Some(Size::items(12_345, false)),
        Some(Size::items(1_234_567, false)),
    ]));
    window
        .update(&mut cx, |track, _, cx| {
            track.mode = FolderSize::Items;
            track.sizes = item_walks;
            cx.notify();
        })
        .unwrap();
    let items_w = cx
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            paint
                .borrow_mut()
                .size_width(FolderSize::Items, &words, window)
        })
        .unwrap();

    let drawn = paint.borrow();
    assert_eq!(
        drawn.prepared(1).expect("file row").size_label,
        words.locale.format_size(123_400_000)
    );
    assert_eq!(
        drawn.prepared(3).expect("5-digit folder").size_label,
        "12,345 items"
    );
    let huge = drawn.prepared(4).expect("7-digit folder");
    assert_eq!(huge.size_label, "1,234,567");
    let drawn_w = f32::from(huge.size.as_ref().expect("size glyph run").line().width);
    assert!(
        drawn_w <= items_w + crate::row::FIT_SLACK,
        "7-digit count ({drawn_w} px) exceeded items_w ({items_w} px)"
    );
}
