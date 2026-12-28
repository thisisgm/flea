//! The active column's size cell: once a window width shows it, no larger width takes it away.
use super::host;
use crate::{
    columns::{
        cache::{Row, Shaping, TrackCache},
        geometry::{name_budget_in, Layout, Slot},
        paint::TrackPaint,
    },
    list::Typeface,
    navigation::sort::Size,
    row::{
        fit_tests::catalog,
        format::{size_text, Words},
    },
    window::{
        composition::Geometry,
        locale::Snapshot,
        startup::{Settings, View},
    },
};
use flea::{jsondoc::Json, protocol::RowFacts, ui_logic_settings_pages::FolderSize};
use std::rc::Rc;

const LANGUAGES: [&str; 3] = ["en", "de", "ru"];
const TEXT_SIZES: [u32; 3] = [14, 18, 20];
/// The shortest name budget beside a size cell that still tells numbered files apart.
const READABLE: usize = 8;

/// The widths need the measures of the face that ships, so they do not rest on the fonts of the machine.
fn context() -> gpui::TestAppContext {
    let cx = host::context();
    let face = include_bytes!("../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice();
    cx.update(|cx| cx.text_system().add_fonts(vec![face.into()]).unwrap());
    cx
}

fn typeface() -> Typeface {
    Typeface {
        font: gpui::font("JetBrains Mono"),
        ..Typeface::omarchy_default()
    }
}

fn settings(mode: &str) -> Settings {
    Settings::from_json(Json::Obj(vec![
        ("view".into(), Json::Str("columns".into())),
        ("folderSize".into(), Json::Str(mode.into())),
    ]))
}

/// The active track's width in a three-column window with the sidebar docked.
fn active_track(width: f32, settings: &Settings) -> f32 {
    let area = Geometry::measure(width, 700., settings, View::Columns, false);
    Layout::new(area.panes[0].width, Some(3.), 0., None)
        .track(Slot::Active)
        .unwrap()
        .width
}

#[test]
fn a_shown_size_cell_never_hides_at_a_larger_window_width() {
    let mut cx = context();
    let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
    for language in LANGUAGES {
        let words = Rc::new(Words::from_catalog(&catalog(language)));
        for base in TEXT_SIZES {
            for (mode, stored) in [(FolderSize::Size, "size"), (FolderSize::Items, "items")] {
                let settings = settings(stored);
                host::change(&mut cx, handle, |_, window, _| {
                    let face = typeface().at_base(base);
                    let metrics = crate::list::Metrics::for_typeface(&face);
                    let mut paint = TrackPaint::new(face);
                    let advance = f32::from(paint.body_advance(window));
                    let mut shown_from = None;
                    for width in 560..=1400u16 {
                        let case = format!("{language} {stored} text {base} at {width} px");
                        let width = f32::from(width);
                        let track = active_track(width, &settings);
                        let (shows, size_w) =
                            paint.size_cell(track, &metrics, advance, mode, &words, window);
                        if shows {
                            shown_from.get_or_insert(width);
                            let name = name_budget_in(track, &metrics, true, true, size_w, advance);
                            assert!(name >= READABLE, "{case}: the name keeps {name} cells");
                        } else {
                            assert_eq!(shown_from, None, "{case}: a shown cell went away");
                        }
                    }
                    assert!(
                        shown_from.is_some_and(|width| width < 820.),
                        "{language} {stored} text {base}: first shown at {shown_from:?}"
                    );
                });
            }
        }
    }
}

#[test]
fn the_drawn_rows_keep_their_sizes_where_the_third_column_appears() {
    for (language, base, mode) in [
        ("de", 14, "items"),
        ("ru", 14, "items"),
        ("ru", 20, "items"),
        ("en", 18, "size"),
        ("en", 20, "size"),
    ] {
        let catalog = catalog(language);
        // The scales draw the 300 px track of a 1092 px window a little narrower than 300 px.
        let whole = [1080., 1091., 1092., 1100., 1140., 1280.].map(|width| (width, 1.));
        let scaled = [16. / 15., 1.125, 1.175, 1.875].map(|scale| (1092., scale));
        for (width, scale) in whole.into_iter().chain(scaled) {
            let mut cx = context();
            let (handle, _requests) = host::open_at(&mut cx, "/srv/a/b/c", width, 3);
            host::change(&mut cx, handle, |shell, window, cx| {
                shell.launch.settings = settings(mode);
                shell.locale = Snapshot {
                    revision: 2,
                    catalog: catalog.clone(),
                };
                let host = shell.panes[0].as_mut().unwrap();
                host.changed(&shell.locale);
                host.list
                    .borrow_mut()
                    .set_typeface(typeface().at_base(base));
                host::settle(shell, window, cx);
            });
            gpui::VisualTestContext::from_window(handle.into(), &cx)
                .simulate_scale_factor_change(scale);
            host::frame(&mut cx, handle);
            host::change(&mut cx, handle, |shell, _, _| {
                let pane = shell.panes[0].as_ref().unwrap();
                let columns = pane.columns.as_ref().unwrap();
                let paint = columns.painters.get(Slot::Active).unwrap().borrow();
                assert_eq!(paint.typeface.body, gpui::px(base as f32));
                assert!(
                    paint.prepared(0).unwrap().size.is_some(),
                    "{language} {mode} text {base} at {width} px, scale {scale}, draws no size"
                );
                let drawn = f32::from(paint.drawn.as_ref().unwrap().bounds.size.width);
                assert!(
                    scale == 1. || drawn < 300.,
                    "scale {scale} draws {drawn} px"
                );
            });
        }
    }
}

#[test]
fn a_drawn_count_keeps_every_digit_in_every_shipped_language() {
    let mut cx = context();
    let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
    let items = settings("items");
    let tracks: Vec<f32> = std::iter::once(300.)
        .chain([1092., 1140., 1200., 1280.].map(|width| active_track(width, &items)))
        .collect();
    let folder = RowFacts {
        name: "folder".into(),
        dir: true,
        ..RowFacts::default()
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    let languages: Vec<String> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().join("flea.json").is_file())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    assert!(languages.len() >= 50, "{languages:?}");
    let mut alone = 0;
    for language in &languages {
        let words = Rc::new(Words::from_catalog(&catalog(language)));
        for base in [14, 16, 18, 20] {
            host::change(&mut cx, handle, |_, window, _| {
                let face = typeface().at_base(base);
                let metrics = crate::list::Metrics::for_typeface(&face);
                let mut paint = TrackPaint::new(face.clone());
                let advance = f32::from(paint.body_advance(window));
                for &track in &tracks {
                    let (shows, size_w) = paint.size_cell(
                        track,
                        &metrics,
                        advance,
                        FolderSize::Items,
                        &words,
                        window,
                    );
                    let name = name_budget_in(track, &metrics, true, true, size_w, advance);
                    assert!(
                        shows && name >= READABLE,
                        "{language} text {base} at {track}"
                    );
                    let shaping = Shaping {
                        font: face.font.clone(),
                        body: face.body,
                        caption: face.caption,
                        plain_cells: name,
                        chevron_cells: name,
                        clip_cells: 0,
                        size: true,
                        size_fit_limit: Some(size_w),
                        languages: false,
                        scale: 1.,
                        words: Rc::clone(&words),
                        locating: false,
                        query: "".into(),
                        jump_matches: None,
                    };
                    let mut cache = TrackCache::default();
                    cache.begin(&shaping, 8);
                    for (row, count) in [2, 12, 128, 1_234, 12_345].into_iter().enumerate() {
                        let walk = Some(Size::items(count, false));
                        let drawn =
                            cache.get(row, Row::Listing(&folder), false, walk, &shaping, window);
                        let label = &drawn.size_label;
                        let number = words.locale.format_count(count as i64);
                        let case = format!("{language} text {base} at {track}: {label:?}");
                        assert!(
                            *label == number || *label == size_text(&folder, walk, &words),
                            "{case}"
                        );
                        assert!(
                            label.contains(&number) && !label.contains('\u{2026}'),
                            "{case}"
                        );
                        let width = f32::from(drawn.size.as_ref().unwrap().line().width);
                        assert!(
                            width <= size_w + crate::row::FIT_SLACK,
                            "{case}: {width} px"
                        );
                        alone += usize::from(*label == number);
                    }
                }
            });
        }
    }
    assert!(alone > 0, "no case was narrow enough to drop its word");
}
