use super::*;
use std::cell::Cell;

fn bare(row: &RowFacts) -> Tile {
    Tile {
        name: row.name.clone(),
        icon: row.icon.clone(),
        mode: row.mode,
        per_line: 16,
        count: 2,
        caption: row.name.clone(),
        lines: Vec::new(),
        mark: Mark::File,
        elided: false,
        widest: 0.,
    }
}

#[test]
fn washes_are_measured_once_per_query_and_label_width() {
    let row = RowFacts {
        name: "notes.txt".into(),
        ..RowFacts::default()
    };
    let mut cache = TileCache::default();
    cache.begin(
        &Shaping {
            listing: 1,
            font: gpui::font("JetBrains Mono"),
            size: gpui::px(13.),
            scale: 1.,
        },
        8,
    );
    cache.get_or_prepare(0, &row, (16, 2), || bare(&row));
    let measured = Cell::new(0);
    let mut measure = |width: f32, query: &str| {
        cache.washes(0, &query.into(), width, |_| {
            measured.set(measured.get() + 1);
            [
                Some(Rect {
                    x: width,
                    y: 0.,
                    width: 1.,
                    height: 1.,
                }),
                None,
            ]
        })
    };
    assert_eq!(measure(129., "no")[0].unwrap().x, 129.);
    assert_eq!(measure(129., "no")[0].unwrap().x, 129.);
    assert_eq!(measured.get(), 1, "a still frame measures nothing");
    assert_eq!(
        measure(130., "no")[0].unwrap().x,
        130.,
        "a wider label with the same cells re-centres its washes"
    );
    assert_eq!(measure(130., "not")[0].unwrap().x, 130.);
    assert_eq!(
        measured.get(),
        3,
        "a new width or a new query measures once each"
    );
}
