//! The active column's size cell: once a window width shows it, no larger width takes it away.
use super::host;
use crate::{
    columns::{
        geometry::{lane, name_budget_in, Layout, Slot},
        paint::TrackPaint,
    },
    list::Typeface,
    row::{fit_tests::catalog, format::Words},
    window::{
        composition::Geometry,
        locale::Snapshot,
        startup::{Settings, View},
    },
};
use flea::{jsondoc::Json, ui_logic_settings_pages::FolderSize};
use std::rc::Rc;

const LANGUAGES: [&str; 3] = ["en", "de", "ru"];
const TEXT_SIZES: [u32; 3] = [14, 18, 20];
/// The shortest name budget beside a size cell that still tells numbered files apart.
const READABLE: usize = 8;

fn settings(mode: &str) -> Settings {
    Settings::from_json(Json::Obj(vec![
        ("view".into(), Json::Str("columns".into())),
        ("folderSize".into(), Json::Str(mode.into())),
    ]))
}

#[test]
fn a_shown_size_cell_never_hides_at_a_larger_window_width() {
    let mut cx = host::context();
    let (handle, _requests) = host::open(&mut cx, "/srv/a/b/c");
    for language in LANGUAGES {
        let words = Rc::new(Words::from_catalog(&catalog(language)));
        for base in TEXT_SIZES {
            for (mode, stored) in [(FolderSize::Size, "size"), (FolderSize::Items, "items")] {
                let settings = settings(stored);
                host::change(&mut cx, handle, |_, window, _| {
                    let face = Typeface::omarchy_default().at_base(base);
                    let lane = lane(&face);
                    let mut paint = TrackPaint::new(face);
                    let advance = f32::from(paint.body_advance(window));
                    let mut shown_from = None;
                    for width in 560..=1400u16 {
                        let case = format!("{language} {stored} text {base} at {width} px");
                        let width = f32::from(width);
                        let area = Geometry::measure(width, 700., &settings, View::Columns, false);
                        let track = Layout::new(area.panes[0].width, Some(3.), 0., None)
                            .track(Slot::Active)
                            .unwrap()
                            .width;
                        let (shows, size_w) =
                            paint.size_cell(track, lane, advance, mode, &words, window);
                        if shows {
                            shown_from.get_or_insert(width);
                            let name = name_budget_in(track, lane, true, true, size_w, advance);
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
        for width in [1080., 1091., 1092., 1100., 1140., 1280.] {
            let mut cx = host::context();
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
                    .set_typeface(Typeface::omarchy_default().at_base(base));
                host::settle(shell, window, cx);
            });
            host::frame(&mut cx, handle);
            host::change(&mut cx, handle, |shell, _, _| {
                let pane = shell.panes[0].as_ref().unwrap();
                let columns = pane.columns.as_ref().unwrap();
                let paint = columns.painters.get(Slot::Active).unwrap().borrow();
                assert_eq!(paint.typeface.body, gpui::px(base as f32));
                assert!(
                    paint.prepared(0).unwrap().size.is_some(),
                    "{language} {mode} text {base} at {width} px draws no size"
                );
            });
        }
    }
}
