//! ui.json "columnOrder" in the layout: where cells stand, which column a narrow pane drops, and where the marks sit.
use super::{resolve, Column, Layout, StoredWidths, Switched, Tokens};
use crate::list::{git, header::handle_at, header::title_key, recent, tags, ListView, Metrics};
use flea::jsondoc::parse;
use gpui::px;
use Column::{Created, Date, Kind, Mode, Size};

const ALL_SHOWN: &str = r#""columns":["name","mode","size","date","created","kind"]"#;

fn tokens() -> Tokens {
    let m = Metrics::at(px(14.));
    Tokens::measure(m.pad, m.slot, m.gap, 7.5, 12.)
}

fn switched(fields: &str) -> Switched {
    Switched::from_settings(&parse(&format!("{{{fields}}}")).unwrap())
}

fn laid(width: f32, fields: &str) -> Layout {
    resolve(width, &tokens(), switched(fields), StoredWidths::default())
}

/// The set a pane one pixel too narrow for the last one draws, narrowing until only the name is left.
fn narrowing(fields: &str) -> Vec<String> {
    let mut sets: Vec<String> = Vec::new();
    for width in (100..1400).rev() {
        let names = laid(width as f32, fields).names();
        if sets.last() != Some(&names) {
            sets.push(names);
        }
    }
    sets
}

#[test]
fn only_column_order_moves_a_column() {
    // An older toggle appended Mode to "columns"; the list draws exactly as it did before columns could move.
    let layout = laid(900., r#""columns":["name","size","date","mode"]"#);
    assert_eq!(layout.names(), "name,mode,size,date");
    let [mode, size] = [Mode, Size].map(|column| layout.cell(column).unwrap());
    assert_eq!(size.x - mode.right(), tokens().gap);
    let shipped = laid(900., r#""columns":["name","mode","size","date"]"#);
    assert_eq!(layout, shipped);
}

#[test]
fn cells_stand_in_the_stored_order_and_mode_keeps_clear_of_a_right_set_neighbour() {
    let t = tokens();
    let order = r#""columnOrder":["kind","date","size","mode","created"]"#;
    let layout = laid(1400., &format!("{ALL_SHOWN},{order}"));
    assert_eq!(layout.names(), "name,kind,date,size,mode,created");
    let cell = |column| layout.cell(column).unwrap();
    assert_eq!(cell(Kind).x - layout.name.right(), t.gap);
    assert_eq!(cell(Date).x - cell(Kind).right(), t.gap);
    assert_eq!(cell(Size).x - cell(Date).right(), t.gap);
    assert_eq!(cell(Mode).x - cell(Size).right(), t.pad + 3. * t.gap);
    assert_eq!(cell(Created).x - cell(Mode).right(), t.gap);
    assert_eq!(cell(Created).right(), 1400. - t.pad);
}

#[test]
fn a_narrow_pane_drops_columns_from_the_right_end_of_the_order() {
    assert_eq!(
        narrowing(ALL_SHOWN),
        [
            "name,mode,size,date,created,kind",
            "name,mode,size,date,created",
            "name,mode,size,date",
            "name,mode,size",
            "name,mode",
            "name"
        ]
    );
    let order = r#""columnOrder":["kind","date","size","mode","created"]"#;
    assert_eq!(
        narrowing(&format!("{ALL_SHOWN},{order}")),
        [
            "name,kind,date,size,mode,created",
            "name,kind,date,size,mode",
            "name,kind,date,size",
            "name,kind,date",
            "name,kind",
            "name"
        ]
    );
    // Issue 693: Kind outlasts Size once it stands to its left, and a hidden column between them changes nothing.
    let issue =
        r#""columns":["name","size","date","kind"],"columnOrder":["kind","mode","date","size"]"#;
    assert_eq!(
        narrowing(issue),
        ["name,kind,date,size", "name,kind,date", "name,kind", "name"]
    );
}

#[test]
fn edges_and_titles_answer_for_the_column_under_the_pointer_in_any_order() {
    let metrics = Metrics::at(px(14.));
    let order = r#""columnOrder":["kind","created","date","mode","size"]"#;
    let layout = laid(1400., &format!("{ALL_SHOWN},{order}"));
    let view = ListView::default();
    for (column, sort) in [
        (Kind, "kind"),
        (Created, "btime"),
        (Date, "mtime"),
        (Mode, ""),
        (Size, "size"),
    ] {
        let cell = layout.cell(column).unwrap();
        let hit = title_key(&layout, &metrics, cell.x + cell.width / 2., false);
        assert_eq!(hit, sort, "{column:?}");
        assert_eq!(handle_at(&layout, &metrics, &view, cell.x), Some(column));
        // A drag widens its own column leftwards; every other keeps its width and its place in the order.
        let wide = layout.previewing(column, cell.width + 40., &tokens(), 1400.);
        assert_eq!(wide.names(), layout.names());
        for other in Column::ALL {
            let grown = if other == column { 40. } else { 0. };
            let before = layout.cell(other).unwrap().width;
            assert_eq!(wide.cell(other).unwrap().width, before + grown, "{other:?}");
        }
        assert_eq!(wide.cell(column).unwrap().right(), cell.right());
    }
}

#[test]
fn marks_follow_mode_only_while_it_stands_beside_the_name() {
    let metrics = Metrics::at(px(14.));
    let shown = r#""columns":["name","mode","size"]"#;
    for reserve in [git::reserve, tags::reserve] {
        let plain = laid(900., shown);
        let marked = reserve(plain, true, metrics.gap);
        let room = plain.name.width - marked.name.width;
        assert!(room > 0.);
        let shift = |plain: Layout, marked: Layout, column| {
            plain.cell(column).unwrap().x - marked.cell(column).unwrap().x
        };
        assert_eq!(shift(plain, marked, Mode), room);
        assert_eq!(shift(plain, marked, Size), 0.);
        let plain = laid(900., &format!(r#"{shown},"columnOrder":["size","mode"]"#));
        let marked = reserve(plain, true, metrics.gap);
        assert_eq!(plain.name.width - marked.name.width, room);
        assert_eq!(shift(plain, marked, Mode), 0.);
        assert_eq!(shift(plain, marked, Size), 0.);
    }
}

#[test]
fn recent_keeps_location_first_and_takes_size_and_used_in_order() {
    let sets = |fields: &str| {
        let mut sets: Vec<String> = Vec::new();
        for width in (100..1200).rev() {
            let stored = StoredWidths::default();
            let layout = recent::layout(width as f32, &tokens(), switched(fields), stored, false);
            let names = layout.names();
            if sets.last() != Some(&names) {
                sets.push(names);
            }
        }
        sets
    };
    assert_eq!(
        sets(""),
        [
            "name,location,size,date",
            "name,size,date",
            "name,size",
            "name"
        ]
    );
    assert_eq!(
        sets(r#""columnOrder":["kind","date","mode","size"]"#),
        [
            "name,location,date,size",
            "name,date,size",
            "name,date",
            "name"
        ]
    );
}
