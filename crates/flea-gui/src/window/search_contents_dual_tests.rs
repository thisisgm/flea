//! Match lines in Dual start on the columns the folder rows beside them use, and follow a switch into and out of Dual.
use super::*;
use crate::{list::Metrics, window::startup::View};

#[gpui::test]
fn contents_rows_stand_on_the_dual_folders_columns(cx: &mut TestAppContext) {
    let (handle, _read) = contents_needle(cx);
    snapshot(cx, handle, 6, 16, "src/main.rs", true);
    for view in [View::List, View::Dual, View::List, View::Dual] {
        edit(cx, handle, |shell, _, cx| {
            shell.dual_focus.retire.cancel();
            shell.view = view;
            cx.notify();
        });
        frame(cx, handle);
        let marks = crate::bfx_cols_tests::frame(cx, handle);
        let (folder, left) = edit(cx, handle, |shell, window, _| {
            let face = shell.active_typeface();
            (
                Metrics::for_typeface(&face).for_dual(view == View::Dual, face.body),
                shell.geometry(window).panes[0].x,
            )
        });
        let language = marks
            .iter()
            .find(|painted| painted.mark.contains("rust"))
            .unwrap_or_else(|| panic!("{view:?}: the match's mark in {marks:?}"));
        let drawn = f32::from(language.bounds.left()) - left;
        let folders = folder.pad + (folder.slot - folder.mark) / 2.;
        assert!(
            (drawn - folders).abs() < 0.01,
            "{view:?}: the mark stands at {drawn}, a folder's at {folders}"
        );
    }
}
