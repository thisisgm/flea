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
        tall: false,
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
        cache.washes(0, &query.into(), (width, 16.), |_| {
            measured.set(measured.get() + 1);
            vec![Rect {
                x: width,
                y: 0.,
                width: 1.,
                height: 1.,
            }]
        })
    };
    assert_eq!(measure(129., "no").unwrap()[0].x, 129.);
    assert_eq!(measure(129., "no").unwrap()[0].x, 129.);
    assert_eq!(measured.get(), 1, "a still frame measures nothing");
    assert_eq!(
        measure(130., "no").unwrap()[0].x,
        130.,
        "a wider label with the same cells re-centres its washes"
    );
    assert_eq!(measure(130., "not").unwrap()[0].x, 130.);
    assert_eq!(
        measured.get(),
        3,
        "a new width or a new query measures once each"
    );
}

#[test]
fn smooth_tile_recency_tracks_hits_replacements_and_kept_tiles() {
    let row = |name: &str| RowFacts {
        name: name.to_owned(),
        ..RowFacts::default()
    };
    let shaping = Shaping {
        listing: 1,
        font: gpui::font("JetBrains Mono"),
        size: gpui::px(13.),
        scale: 1.,
    };
    let mut cache = TileCache::default();
    cache.begin(&shaping, 3);
    let prepare = |cache: &mut TileCache, index, row: &RowFacts| {
        cache.get_or_prepare(index, row, (16, 2), || bare(row))
    };
    let first = prepare(&mut cache, 0, &row("first"));
    prepare(&mut cache, 1, &row("old"));
    prepare(&mut cache, 2, &row("cold"));
    assert!(Rc::ptr_eq(&prepare(&mut cache, 0, &row("first")), &first));
    let replacement = prepare(&mut cache, 1, &row("replacement"));
    assert_eq!(replacement.name, "replacement");
    assert_eq!(cache.size(), 3);
    assert_eq!(cache.recency.len(), 3);

    prepare(&mut cache, 3, &row("new"));
    assert!(cache.kept(2).is_none());
    assert!(Rc::ptr_eq(&cache.kept(0).unwrap(), &first));
    cache.begin(&shaping, 2);
    assert!(cache.kept(1).is_none());
    cache.begin(&shaping, 1);
    assert!(cache.kept(3).is_none());
    assert!(Rc::ptr_eq(&cache.kept(0).unwrap(), &first));
    assert_eq!(cache.recency.len(), 1);

    cache.begin(
        &Shaping {
            listing: 2,
            ..shaping
        },
        1,
    );
    assert_eq!(cache.size(), 0);
    assert!(cache.recency.is_empty());
}

#[test]
fn smooth_tile_shrink_exits_if_recency_is_empty() {
    let row = RowFacts::default();
    let shaping = Shaping {
        listing: 1,
        font: gpui::font("JetBrains Mono"),
        size: gpui::px(13.),
        scale: 1.,
    };
    let mut cache = TileCache::default();
    cache.begin(&shaping, 2);
    for index in 0..2 {
        cache.get_or_prepare(index, &row, (16, 2), || bare(&row));
    }
    cache.recency.clear();
    cache.begin(&shaping, 1);
    assert_eq!(cache.size(), 2);
}

#[test]
fn issue_719_grid_split_suffix_keeps_the_dot_first_in_plain_and_cursor_text() {
    use crate::row::filename::tests::assert_extension;

    let mut cx = crate::list::bench::real_cx();
    let mut handle = cx.add_empty_window();
    handle.update(|window, _| {
        let shaping = Shaping {
            listing: 1,
            font: gpui::font("DejaVu Sans"),
            size: gpui::px(14.),
            scale: window.scale_factor(),
        };
        let facts = RowFacts {
            name: "\u{5d0}.abcdefghijklmnop".into(),
            ..Default::default()
        };
        let tile = prepare(&facts, 12, 2, &shaping, window);
        assert_eq!(tile.caption, "\u{5d0}.abcdefghij\nklmnop");
        let marks = captions::caption_marks(&tile.caption, ".a");
        let cursor = bold(&tile, &marks, &shaping, window);
        for line in [&tile.lines[0], cursor[0].as_ref().unwrap()] {
            assert_extension(
                line.run.line(),
                &tile.caption[line.range.clone()],
                ".abcdefghij",
            );
        }
    });
}

#[test]
fn issue_719_grid_caption_wraps_the_year_with_its_extension() {
    use crate::row::filename::tests::glyph_x;

    let mut cx = crate::list::bench::real_cx();
    let mut handle = cx.add_empty_window();
    handle.update(|window, _| {
        let shaping = Shaping {
            listing: 1,
            font: gpui::font("DejaVu Sans"),
            size: gpui::px(14.),
            scale: window.scale_factor(),
        };
        for (name, cells, expected) in [
            ("\u{5d0}2026.mkv", 8, "\u{5d0}\n2026.mkv"),
            (
                "\u{5d0} My Movie 2026.mkv",
                16,
                "\u{5d0} My Movie \n2026.mkv",
            ),
        ] {
            let facts = RowFacts {
                name: name.into(),
                ..Default::default()
            };
            let tile = prepare(&facts, cells, 2, &shaping, window);
            assert_eq!(tile.caption, expected);
            let marks = captions::caption_marks(&tile.caption, "2026");
            let cursor = bold(&tile, &marks, &shaping, window);
            for line in [&tile.lines[1], cursor[1].as_ref().unwrap()] {
                let line = line.run.line();
                let byte = line.len - '\u{2069}'.len_utf8() - "2026.mkv".len();
                assert!((byte..byte + 7).all(|at| glyph_x(line, at) < glyph_x(line, at + 1)));
            }
        }
    });
}
