use super::super::{
    bench::{english, held},
    columns::{resolve, Column, StoredWidths, Switched, Tokens},
    header::{cell_text, right_aligned, title_key},
    ListView, Metrics,
};
use crate::row::format::{date_text, Words};
use flea::{jsondoc::parse, protocol::RowFacts};
use gpui::px;
use std::rc::Rc;

#[test]
fn issue_535_created_column_ships_off_lays_out_next_to_modified_and_maps_to_btime() {
    assert!(!Switched::default().on(Column::Created));
    let data = parse(r#"{"columns":["name","size","date","created","kind"]}"#).unwrap();
    let switched = Switched::from_settings(&data);
    assert!(switched.on(Column::Created));
    assert!(!switched.for_dual(true).on(Column::Created));

    let metrics = Metrics::at(px(14.));
    let tokens = Tokens::measure(metrics.pad, metrics.slot, metrics.gap, 7.5, 12.);
    let wide = resolve(1200., &tokens, switched, StoredWidths::default());
    assert_eq!(wide.names(), "name,size,date,created,kind");
    let date = wide.cell(Column::Date).expect("modified cell");
    let created = wide.cell(Column::Created).expect("created cell");
    let kind = wide.cell(Column::Kind).expect("kind cell");
    assert!(date.right() <= created.x && created.right() <= kind.x);
    assert!(right_aligned(Some(Column::Created)));
    assert_eq!(title_key(&wide, &metrics, created.x + 2., false), "btime");

    // Narrowing drops Kind first, then Created before Modified.
    let size_w = wide.cells[Column::Size.slot()].unwrap().width;
    let drop_kind = resolve(
        wide.name.x
            + tokens.name_min
            + size_w
            + date.width
            + created.width
            + 3. * tokens.gap
            + tokens.pad,
        &tokens,
        switched,
        StoredWidths::default(),
    );
    assert_eq!(drop_kind.names(), "name,size,date,created");
    let drop_created = resolve(
        wide.name.x + tokens.name_min + size_w + date.width + 2. * tokens.gap + tokens.pad,
        &tokens,
        switched,
        StoredWidths::default(),
    );
    assert_eq!(drop_created.names(), "name,size,date");
}

#[test]
fn issue_535_created_cell_formats_birth_time_and_uses_dashes_when_absent() {
    let words = Words::from_catalog(&english());
    let view = ListView {
        words: Rc::new(words.clone()),
        ..ListView::default()
    };
    let present = RowFacts {
        name: "photo.jpg".into(),
        mtime: 1_700_000_000,
        birth: Some(1_760_600_000),
        mode: 0o100644,
        ..RowFacts::default()
    };
    let absent = RowFacts {
        name: "legacy.jpg".into(),
        mtime: 1_700_000_000,
        birth: None,
        mode: 0o100644,
        ..RowFacts::default()
    };
    let rows = held(vec![present, absent]);
    assert_eq!(
        cell_text(Column::Created, &rows, 0, &view),
        Some(date_text(1_760_600_000, &words))
    );
    assert_eq!(
        cell_text(Column::Created, &rows, 1, &view),
        Some("--".into())
    );
}
