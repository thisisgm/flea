//! Non-default column-order layout tests: cell positions, dropped columns, resize previews, and Mode leading.
use crate::list::columns::{resolve, Column, StoredWidths, Switched, Tokens};
use crate::list::Metrics;
use gpui::px;

fn tokens() -> Tokens {
    let m = Metrics::at(px(14.));
    Tokens::measure(m.pad, 19., m.gap, 7., 13.)
}

fn switched(columns: &str) -> Switched {
    let doc = flea::jsondoc::parse(&format!(r#"{{"columns":{columns}}}"#)).unwrap();
    Switched::from_settings(&doc)
}

#[test]
fn resolve_places_cells_in_saved_non_default_order() {
    let t = tokens();
    let layout = resolve(
        900.,
        &t,
        switched(r#"["name","date","size","mode"]"#),
        StoredWidths::default(),
    );
    let date = layout.cell(Column::Date).expect("Date drawn");
    let size = layout.cell(Column::Size).expect("Size drawn");
    let mode = layout.cell(Column::Mode).expect("Mode drawn");
    assert!(date.x < size.x, "Date ({}) must sit left of Size ({})", date.x, size.x);
    assert!(size.x < mode.x, "Size ({}) must sit left of Mode ({})", size.x, mode.x);
    assert_eq!(layout.names(), "name,date,size,mode");
}

#[test]
fn resolve_drops_in_drop_order_while_preserving_custom_order() {
    let t = tokens();
    let sw = switched(r#"["name","kind","date","size","mode"]"#);
    let full = resolve(1100., &t, sw, StoredWidths::default());
    assert!(full.shown(Column::Kind));
    // Shrink width so Date, Size, and Mode fit at their floors, leaving no room for Kind (first in DROP_ORDER).
    let base = t.pad * 2. + t.icon + t.gap + t.name_min;
    let narrow = resolve(
        base + t.measured[Column::Date.slot()]
            + t.measured[Column::Size.slot()]
            + t.measured[Column::Mode.slot()]
            + t.gap * 3.,
        &t,
        sw,
        StoredWidths::default(),
    );
    assert!(!narrow.shown(Column::Kind), "Kind drops before Date/Size/Mode");
    let date = narrow.cell(Column::Date).expect("Date remains");
    let size = narrow.cell(Column::Size).expect("Size remains");
    let mode = narrow.cell(Column::Mode).expect("Mode remains");
    assert!(date.x < size.x && size.x < mode.x);
    assert_eq!(narrow.names(), "name,date,size,mode");
}

#[test]
fn previewing_resize_preserves_custom_column_order() {
    let t = tokens();
    let layout = resolve(
        900.,
        &t,
        switched(r#"["name","date","size"]"#),
        StoredWidths::default(),
    );
    let preview = layout.previewing(Column::Date, 220., &t, 900.);
    let date = preview.cell(Column::Date).expect("Date drawn in preview");
    let size = preview.cell(Column::Size).expect("Size drawn in preview");
    assert_eq!(date.width, 220.);
    assert!(date.x < size.x, "previewing must keep Date left of Size");
    assert_eq!(preview.names(), "name,date,size");
}

#[test]
fn mode_leads_only_when_mode_is_leftmost_drawn_column() {
    let t = tokens();
    let leading = resolve(
        900.,
        &t,
        switched(r#"["name","mode","size","date"]"#),
        StoredWidths::default(),
    );
    assert!(leading.mode_leads());

    let trailing = resolve(
        900.,
        &t,
        switched(r#"["name","size","mode","date"]"#),
        StoredWidths::default(),
    );
    assert!(
        !trailing.mode_leads(),
        "tags/Git stay beside Name once Mode no longer leads"
    );
}
