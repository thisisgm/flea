use super::super::{
    bench::{bench_typeface, english, held, real_cx},
    columns::{resolve, Column, StoredWidths, Switched, Tokens},
    header::{cell_text, right_aligned, title_key},
    pane::Held,
    ListElement, ListState, ListView, Metrics, Palette, RowStates,
};
use crate::row::format::{date_text, Words};
use flea::{jsondoc::parse, protocol::RowFacts};
use gpui::{div, prelude::*, px, size, Context, GlyphRun, Hsla, IntoElement, Render, Window};
use std::{cell::RefCell, rc::Rc};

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

struct Pane {
    held: Rc<Held>,
    states: RowStates,
    list: Rc<RefCell<ListState>>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(ListElement::with_states(
            Rc::clone(&self.held),
            0.,
            self.states.clone(),
            Rc::clone(&self.list),
        ))
    }
}

/// Paints the rows once and returns each row's Modified and Created inks, with the palette they were drawn from.
fn date_inks(
    rows: &Rc<Held>,
    states: &RowStates,
    today: Option<i64>,
) -> (Vec<(Hsla, Hsla)>, Palette) {
    let mut cx = real_cx();
    let mut state = ListState::new(bench_typeface());
    state.set_words(Words::from_catalog(&english()));
    state.view.switched =
        Switched::from_settings(&parse(r#"{"columns":["name","size","date","created"]}"#).unwrap());
    state.view.today = today;
    state.view.dual = true;
    let list = Rc::new(RefCell::new(state));
    let pane = Pane {
        held: Rc::clone(rows),
        states: states.clone(),
        list: Rc::clone(&list),
    };
    let window = cx.open_window(size(px(1200.), px(400.)), |_, _| pane);
    let painted = crate::bfx_cols_tests::frame(&mut cx, window);
    let state = list.borrow();
    let ink = |line: &GlyphRun| {
        painted
            .iter()
            .find(|cell| cell.run == line as *const GlyphRun as usize)
            .and_then(|cell| cell.ink)
            .expect("the cell was painted")
    };
    let inks = state
        .visible
        .iter()
        .map(|row| {
            let cells = row.prepared.as_ref().expect("the row is held");
            (ink(&cells.date), ink(&cells.created))
        })
        .collect();
    (inks, state.drawn.palette.expect("the frame was drawn"))
}

#[test]
fn issue_535_highlight_today_lights_a_created_cell_by_its_birth_time_alone() {
    const TODAY: i64 = 1_760_600_000;
    let row = |name: &str, mtime: i64, birth: Option<i64>| RowFacts {
        name: name.into(),
        mtime,
        birth,
        mode: 0o100644,
        ..RowFacts::default()
    };
    let rows = held(vec![
        row("born-today.txt", TODAY - 1, Some(TODAY)),
        row("born-earlier.txt", TODAY, Some(TODAY - 1)),
        row("no-birth.txt", TODAY, None),
        row("marked.txt", TODAY, Some(TODAY)),
        row("cursor.txt", TODAY, Some(TODAY)),
    ]);
    // The other pane of a dual window: its cursor is lifted and still quiet, so a lit cell there would show.
    let states = RowStates {
        listing: rows.listing,
        cursor: Some(4),
        selected: Some(Rc::from([3])),
        ..RowStates::default()
    };
    let (lit, palette) = date_inks(&rows, &states, Some(TODAY));
    let (bright, dim) = (palette.foreground, palette.metadata);
    assert_ne!(bright, dim, "the fixture needs two inks");
    assert_eq!(lit[0], (dim, bright), "born today, modified earlier");
    assert_eq!(lit[1], (bright, dim), "born earlier, modified today");
    assert_eq!(lit[2], (bright, dim), "no birth time is never today");

    let (off, _) = date_inks(&rows, &states, None);
    assert_eq!(off[..3], [(dim, dim); 3], "the setting is off");
    assert_eq!(lit[3..], off[3..], "a lifted row keeps its own ink");
    for (date, created) in &lit[3..] {
        assert_ne!(*date, bright);
        assert_ne!(*created, bright);
    }
}
