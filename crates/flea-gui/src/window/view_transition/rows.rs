//! One row recipe: every pane content puts its mark and its label on the listing's columns, and every header on one line.
use super::rig::{Place, Rig, SIZES};
use crate::{
    columns::geometry::Slot,
    g2::{
        archive_flash::flash::{Flash, SEL_STEP_BAR},
        trash_browser::board::Board,
    },
    list::{Metrics, Typeface},
    window::startup::View,
};
use gpui::{px, TestAppContext};

/// The Columns' first painted row: its mark's box and its label's start, both from the track's own edge.
fn columns_row(rig: &mut Rig) -> (f32, f32, f32, f32) {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let painter = columns.painters.get(Slot::Active).unwrap().borrow();
        let drawn = painter.drawn.as_ref().unwrap();
        let marks = painter.language_paint.borrow();
        let mark = marks
            .iter()
            .find(|mark| mark.index == 1)
            .expect("row 1 is painted");
        let top = f32::from(drawn.bounds.top()) + drawn.row_height - drawn.scroll;
        (
            mark.label_x - f32::from(drawn.bounds.left()),
            f32::from(mark.slot.top()) - top,
            f32::from(mark.slot.size.height),
            drawn.row_height,
        )
    })
}

/// Negative control 7, Trash: the label starts where a folder's does.
#[test]
fn control_07_trash_rows_stand_on_the_listings_columns() {
    for text in 9..=20 {
        let face = Typeface::omarchy_default().at_base(text);
        let board = Board::at(&face);
        assert_eq!(
            board.pad_x + board.slot + board.gap,
            Metrics::for_typeface(&face).label_x(),
            "text {text}"
        );
        assert!(board.glyph <= board.row_h, "text {text}");
    }
}

/// Negative control 7, Columns: the label starts where List's does, and the mark fits its row in every density.
#[gpui::test]
fn control_07_columns_rows_stand_on_the_listings_columns(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.view(View::Columns);
    for text in 9..=20 {
        rig.text(text);
        for density in ["compact", "tight"] {
            rig.density(density);
            let metrics = rig.edit(|shell, _, _| Metrics::for_typeface(&shell.active_typeface()));
            let (label, top, mark, row) = columns_row(&mut rig);
            let at = format!("text {text} {density}");
            assert_eq!(label, metrics.label_x(), "{at}: label");
            assert!(
                top >= -0.5 && top + mark <= row + 0.5,
                "{at}: mark {top}+{mark} in {row}"
            );
        }
    }
    rig.done();
}

/// Negative control 7, Flash: its rows start where a folder's label does, in List and in Dual.
#[gpui::test]
fn control_07_flash_rows_stand_on_the_listings_columns(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    for view in [View::List, View::Dual] {
        rig.view(view);
        for text in 9..=20 {
            rig.text(text);
            rig.enter(Place::Flash, 0);
            // A running write draws its bar under the name column, from the rows' own label start.
            rig.edit(|shell, _, cx| {
                let catalog = shell.locale.catalog.clone();
                let flash = &mut shell.operations.archive.flash;
                flash.start_transfer(&catalog, 1, 4294967296, true, 0);
                cx.notify();
            });
            rig.draw();
            let pane = rig.cx.debug_bounds("op2-flash").expect("Flash is drawn");
            let bar = rig.cx.debug_bounds(SEL_STEP_BAR).expect("its running bar");
            let face = rig.edit(|shell, _, _| shell.active_typeface());
            let metrics = Metrics::for_typeface(&face).for_dual(view == View::Dual, face.body);
            assert!(
                (f32::from(bar.left() - pane.left()) - metrics.label_x()).abs() < 0.01,
                "text {text} {view:?}: {bar:?} in {pane:?}, label {}",
                metrics.label_x()
            );
            rig.edit(|shell, _, _| shell.operations.archive.flash = Flash::closed());
        }
    }
    rig.done();
}

/// Negative control 8: beside a folder in Dual, a cover's header ends on the folder's header line.
#[gpui::test]
fn control_08_a_dual_covers_header_ends_on_its_siblings_line(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.view(View::Dual);
    for text in 9..=20 {
        rig.text(text);
        rig.enter(Place::Trash, 1);
        let folder = rig.painted("header-0").expect("the folder's header");
        let trash = rig.cx.debug_bounds("trash-header").expect("Trash's header");
        assert_eq!(
            f32::from(trash.bottom()),
            folder[1] + folder[3],
            "text {text}: Trash's column header"
        );
        rig.leave(Place::Trash, 1);
        rig.enter(Place::Flash, 1);
        let path = rig.painted("path-0").expect("the folder's path strip");
        let strip = rig
            .cx
            .debug_bounds("op2-flash-strip")
            .expect("Flash's strip");
        assert_eq!(
            (strip.top(), strip.bottom()),
            (px(path[1]), px(path[1] + path[3])),
            "text {text}: Flash's strip"
        );
        rig.leave(Place::Flash, 1);
    }
    rig.done();
}
