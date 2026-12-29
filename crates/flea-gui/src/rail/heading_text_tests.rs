//! A tracked heading is elided at its letterspaced width, clear of the disclosure mark and the plus.
use super::*;
use crate::locale_geometry::Direction;
use gpui::Bounds;

#[test]
fn a_long_tracked_heading_stays_clear_of_its_mark_and_the_plus() {
    for (width, base, letters) in [(160., 12, 19), (224., 14, 24)] {
        for has_add in [false, true] {
            with_rail_font(base, |window, face| {
                let mut plugin = section("", Group::Plugin, &["nas"]);
                plugin.heading = "W".repeat(letters).into();
                plugin.has_add = has_add;
                let mut cache = text::Cache::default();
                let laid = layout(
                    &[plugin],
                    (width, 300.),
                    &face,
                    &face,
                    &RowsModel::default(),
                    window,
                    &mut cache,
                );
                let metrics = RailMetrics::for_typeface(&face);
                let header = &laid.headers[0];
                let text = cache.get(
                    &header.text,
                    face.caption,
                    header.available,
                    header.tracking,
                    &face,
                    window,
                );
                let (offset, last) = text.runs.last().unwrap();
                let ink = offset + f32::from(last.line().width);
                let label = Rect::new(header.rect.x, 0., ink, 10.);
                let mark = Rect::new(
                    header.rect.x + header.rect.width + metrics.gap,
                    0.,
                    metrics.slot,
                    10.,
                );
                let name = format!("{width} wide at {base}, plus {has_add}");
                assert!(text.runs.len() > 1, "{name}: letters keep their tracking");
                let rail = box_of(Rect::new(0., 0., width, 300.));
                for direction in [Direction::default(), Direction::from_locale(&rtl())] {
                    let on = |rect: Rect| direction.rect(rail, box_of(rect));
                    let apart = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                        a.right() <= b.left() + px(0.01) || b.right() <= a.left() + px(0.01)
                    };
                    assert!(
                        apart(on(label), on(mark)),
                        "{name}: ink {ink} under the mark"
                    );
                    assert!(on(mark).left() >= rail.left() && on(mark).right() <= rail.right());
                    if let Some(add) = header.add {
                        let hit = Rect {
                            y: 0.,
                            ..add_hit(add)
                        };
                        assert!(apart(on(mark), on(hit)), "{name}: mark in the press box");
                    }
                }
            });
        }
    }
}

fn rtl() -> flea::i18n::Locale {
    let mut locale = crate::test_catalogs::english().locale().clone();
    locale.right_to_left = true;
    locale
}
