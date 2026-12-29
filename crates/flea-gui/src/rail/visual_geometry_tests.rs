//! HIG rail line boxes, including the extra group and the surfaces without ordinary chrome.
use super::*;
use crate::g2::rail_places::content::DrawnRow;
use flea::ui_logic_rail_places::rail::{Group, Kind};
use gpui::AppContext;

fn section(heading: &'static str, group: Group, labels: &[&str]) -> DrawnSection {
    DrawnSection {
        heading: heading.into(),
        caseless: false,
        has_add: group == Group::Network,
        rows: labels
            .iter()
            .map(|label| DrawnRow {
                label: label.to_string().into(),
                glyph: "house",
                owned: None,
                mark: RowMark::None,
                group,
                kind: Kind::Home,
                mounted: None,
                releasable: false,
                error: None,
                size: "".into(),
                usage: None,
                usage_label: "".into(),
            })
            .collect(),
    }
}

#[test]
fn visual_geometry_rail_metrics_interpolate_and_then_scale() {
    for (base, top, heading, gap, row) in [
        (15, 9., 35., 11., 31.),
        (16, 9., 36., 11., 33.),
        (17, 9., 38., 11., 35.),
        (18, 8., 39., 10., 37.),
        (19, 8., 41., 10., 39.),
        (20, 8., 42., 10., 41.),
        (24, 10., 50., 12., 49.),
        (28, 11., 59., 14., 57.),
    ] {
        let metrics = RailMetrics::for_typeface(&Typeface::omarchy_default().at_base(base));
        let (pad, horizontal_gap) = if base <= 20 {
            (14., 9.)
        } else {
            (
                (14. * base as f32 / 20.).round(),
                (9. * base as f32 / 20.).round(),
            )
        };
        assert_eq!(
            (metrics.pad, metrics.gap),
            (pad, horizontal_gap),
            "size {base}"
        );
        assert_eq!(
            (metrics.top, metrics.heading, metrics.panel_gap, metrics.row),
            (top, Some(heading), gap, row),
            "size {base}"
        );
    }
    for base in [10, 12, 14] {
        let face = Typeface::omarchy_default().at_base(base);
        let list = crate::list::Metrics::for_typeface(&face);
        let metrics = RailMetrics::for_typeface(&face);
        assert_eq!(metrics.top, list.pad);
        assert_eq!(metrics.heading, None);
        assert_eq!((metrics.pad, metrics.gap), (list.pad, list.gap));
        assert_eq!(
            metrics.row,
            (list.nominal_row * RAIL_ROW_SCALE as f32).round()
        );
        assert_eq!(
            metrics.panel_gap,
            (PANEL_GAP * base as f32 / OEM_BASE).round()
        );
    }
}

fn with_rail_font(base: u32, check: impl FnOnce(&Window, Typeface)) {
    let text_system = gpui_platform::current_platform(true).text_system();
    text_system
        .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
            "../../tests/fonts/JetBrainsMono-Regular.ttf"
        ))])
        .expect("the HIG font fixture loads");
    let mut cx = gpui::TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        None,
        text_system,
    );
    let handle = cx.add_window(|_, _| gpui::Empty);
    cx.update_window(handle.into(), |_, window, _| {
        let face = Typeface {
            font: gpui::font("JetBrains Mono"),
            ..Typeface::omarchy_default().at_base(base)
        };
        check(window, face);
    })
    .unwrap();
}

#[test]
fn visual_geometry_size20_rail_uses_the_compressed_board_bands() {
    with_rail_font(20, |window, face| {
        let sections = [
            section("PLACES", Group::Home, &["Home", "Trash"]),
            section("NETWORK", Group::Network, &["NAS"]),
            section("DEVICES", Group::Device, &["QEMU HARDDISK"]),
        ];
        let laid = layout(
            &sections,
            (274., 626.),
            &face,
            &face,
            &RowsModel::default(),
            window,
            &mut text::Cache::default(),
        );
        assert_eq!(laid.headers.len(), 3);
        assert_eq!(laid.rows.len(), 4);
        for header in &laid.headers {
            assert_eq!(header.rect.x, 14., "{} heading inset", header.text);
        }
        for (header, (top, height)) in
            laid.headers
                .iter()
                .zip([(8., 42.), (132., 52.), (225., 52.)])
        {
            assert_eq!(
                (header.rect.y, header.rect.height),
                (top, height),
                "{}",
                header.text
            );
        }
        for (row, top) in laid.rows.iter().zip([50., 91., 184., 277.]) {
            assert_eq!((row.rect.y, row.rect.height), (top, 41.), "{}", row.label);
            assert_eq!(row.label_rect.x, 44., "{} label inset", row.label);
        }
        let mut full_home = [
            section(
                "PLACES",
                Group::Home,
                &[
                    "Home",
                    "Desktop",
                    "Downloads",
                    "Documents",
                    "Music",
                    "Pictures",
                    "Videos",
                    "Projects",
                    "Public",
                    "Templates",
                    "Trash",
                ],
            ),
            section("NETWORK", Group::Network, &[]),
            section("DEVICES", Group::Device, &["Archive"]),
        ];
        let rail = |sections: &[DrawnSection], height, scroll| {
            let model = RowsModel {
                scroll,
                cursor: Some(11),
                ..RowsModel::default()
            };
            layout(
                sections,
                (192., height),
                &face,
                &face,
                &model,
                window,
                &mut text::Cache::default(),
            )
        };
        // The 900 by 700 client loses a 37 px strip when the second tab opens.
        for height in [614., 577., 576.] {
            let short = rail(&full_home, height, 0.);
            assert!(short.content_height <= height);
            assert_eq!(short.rows.len(), 12);
            let device = &short.rows[11];
            assert_eq!(device.label, "Archive");
            assert_eq!(device.rect.height, 41.);
            assert!(device.rect.y + device.rect.height <= height);
            assert_eq!(short.cursor_y, Some(device.rect.y));
            for header in short.headers {
                assert!(header.top_padding >= 0.);
                assert!(header.top_padding + header.text_height <= header.rect.height);
            }
        }
        full_home[2] = section("DEVICES", Group::Device, &["Archive", "Backup"]);
        let tabs = rail(&full_home, 577., 0.);
        assert!(tabs.row(11).unwrap().rect.y + 41. <= tabs.height);
        let end = rail(&full_home, 577., tabs.content_height - tabs.height);
        assert_eq!(end.row(12).unwrap().label, "Backup");
        assert!(end.row(12).unwrap().rect.y + 41. <= end.height);

        let tiny = rail(&full_home, 575., 0.);
        assert!(tiny.headers[2].rect.y + tiny.headers[2].top_padding >= tiny.height);
        let scrolled = rail(&full_home, 575., tiny.cursor_y.unwrap() + 41. - tiny.height);
        assert_eq!(scrolled.content_height, tiny.content_height);
        assert_eq!(scrolled.row(11).unwrap().rect.y + 41., tiny.height);
        assert!(scrolled.headers[2].rect.y + scrolled.headers[2].top_padding < tiny.height);
    });
}

#[test]
fn visual_geometry_rail_board_boxes_do_not_compress_later_groups() {
    with_rail_font(14, |window, face| {
        for favorites in [false, true] {
            let mut sections = vec![section("PLACES", Group::Home, &["Home", "Trash"])];
            if favorites {
                sections.push(section("FAVORITES", Group::Favorite, &["Work"]));
            }
            sections.extend([
                section("NETWORK", Group::Network, &["NAS"]),
                section("DEVICES", Group::Device, &["QEMU HARDDISK"]),
            ]);
            let laid = layout(
                &sections,
                (192., 673.),
                &face,
                &face,
                &RowsModel::default(),
                window,
                &mut text::Cache::default(),
            );
            let headers = if favorites {
                vec![14., 100., 173., 246.]
            } else {
                vec![14., 100., 173.]
            };
            assert_eq!(laid.headers.len(), headers.len());
            for (header, top) in laid.headers.iter().zip(headers) {
                assert_eq!(header.rect.y, top, "{} heading top", header.text);
                assert_eq!(header.rect.height, if top == 14. { 28. } else { 44. });
            }
            let rows = if favorites {
                vec![42., 71., 144., 217., 290.]
            } else {
                vec![42., 71., 144., 217.]
            };
            assert_eq!(laid.rows.len(), rows.len());
            for (row, top) in laid.rows.iter().zip(rows) {
                assert_eq!(row.rect.y, top, "{} row and menu anchor", row.label);
                assert_eq!(row.rect.height, 29.);
            }
            let home = &laid.rows[0];
            let run = text::Cache::default().get("Home", face.body, 150., 0., &face, window);
            assert!((home.label_rect.y - (42. + (29. - run.height) / 2. - 1.)).abs() < 0.001);
        }
    });
}

#[test]
fn a_locked_device_keeps_the_detail_slot_without_a_second_state_mark() {
    with_rail_font(14, |window, face| {
        let mut drives = section("DEVICES", Group::Device, &["Archive", "External"]);
        for (row, glyph) in drives.rows.iter_mut().zip(["lock", "drive"]) {
            row.kind = Kind::Volume;
            row.glyph = glyph;
            row.mounted = Some(false);
        }
        let laid = layout(
            &[drives],
            (192., 600.),
            &face,
            &face,
            &RowsModel::default(),
            window,
            &mut text::Cache::default(),
        );
        assert!(!laid.rows[0].indicator_visible);
        assert!(laid.rows[1].indicator_visible);
        assert_eq!(laid.rows[0].indicator_rect.x, laid.rows[1].indicator_rect.x);
    });
}

#[gpui::test]
fn smooth_rail_layout_runs_once_until_scroll_changes(cx: &mut gpui::TestAppContext) {
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let producer = cx.new(|cx| {
            crate::g2::rail_places::producer::Producer::from_sections(
                std::sync::Arc::new(crate::test_catalogs::english()),
                Vec::new(),
                "/bin/false".into(),
                cx,
            )
        });
        let drawn = producer.read(cx);
        let model = drawn.model.clone();
        let mut element = RailElement::new(
            model.clone(),
            drawn.laid.clone(),
            drawn.typeface.clone(),
            producer,
        );
        let bounds = Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(240.), px(360.)));
        let before = LAYOUT_CALLS.with(std::cell::Cell::get);
        element.prepaint_rows(bounds, window, cx);
        assert_eq!(LAYOUT_CALLS.with(std::cell::Cell::get), before + 1);
        model.borrow_mut().scroll = 20.;
        element.prepaint_rows(bounds, window, cx);
        assert_eq!(model.borrow().scroll, 0.);
        assert_eq!(LAYOUT_CALLS.with(std::cell::Cell::get), before + 3);
    });
}

struct DrivesView {
    model: Rc<std::cell::RefCell<RowsModel>>,
    laid: Rc<std::cell::RefCell<Laid>>,
    face: Typeface,
    producer: gpui::Entity<crate::g2::rail_places::producer::Producer>,
}

impl gpui::Render for DrivesView {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        RailElement::new(
            self.model.clone(),
            self.laid.clone(),
            self.face.clone(),
            self.producer.clone(),
        )
    }
}

#[gpui::test]
fn the_lit_place_keeps_its_idle_label_and_drive_squares_fill_by_mount_state(
    cx: &mut gpui::TestAppContext,
) {
    let mut drives = section("DEVICES", Group::Device, &["Mounted", "Unmounted"]);
    for (row, mounted) in drives.rows.iter_mut().zip([true, false]) {
        row.kind = Kind::Volume;
        row.glyph = "drive";
        row.mounted = Some(mounted);
    }
    let model = Rc::new(std::cell::RefCell::new(RowsModel {
        sections: vec![drives].into(),
        ..RowsModel::default()
    }));
    let laid = Rc::new(std::cell::RefCell::new(Laid::default()));
    let (_, cx) = cx.add_window_view(|_, cx| DrivesView {
        model: model.clone(),
        laid: laid.clone(),
        face: Typeface::omarchy_default().at_base(14),
        producer: cx.new(|cx| {
            crate::g2::rail_places::producer::Producer::from_sections(
                std::sync::Arc::new(crate::test_catalogs::english()),
                Vec::new(),
                "/bin/false".into(),
                cx,
            )
        }),
    });
    cx.run_until_parked();
    let draw = |lit, cx: &mut gpui::VisualTestContext| {
        model.borrow_mut().lit = lit;
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            (
                model.borrow().shape_misses(),
                window.painted_quads(),
                window.scale_factor(),
            )
        })
    };
    let (idle, ..) = draw(None, cx);
    let (lit, quads, scale) = draw(Some(0), cx);
    // The cache is keyed by face, so a heavier current label would shape again.
    assert_eq!(lit, idle, "the current place reuses its idle label");
    let inks = crate::palette::mount_inks(&crate::palette::Theme::default());
    let laid = laid.borrow();
    for (row, ink) in laid.rows.iter().zip(inks) {
        let slot = row.indicator_rect;
        let square = quads
            .iter()
            .find(|quad| {
                let centre = quad.bounds.center();
                let (x, y) = (centre.x.0 / scale, centre.y.0 / scale);
                (slot.x..slot.x + slot.width).contains(&x)
                    && (slot.y..slot.y + slot.height).contains(&y)
            })
            .unwrap_or_else(|| panic!("{} has no square", row.label));
        assert_eq!(square.background.as_solid(), Some(ink), "{}", row.label);
        assert_eq!(square.border_widths.top.0, 0., "{}", row.label);
    }
}

#[path = "heading_text_tests.rs"]
mod heading_text;
