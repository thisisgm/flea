//! A settings change to preview.thumbSize or density re-lays an open Grid without leaving the view.
use crate::grid::geometry::{Density, ThumbSize};
use crate::grid::join_tests::frame;
use crate::grid::wrap_tests::configured;
use crate::grid::Shown;
use gpui::TestAppContext;

#[gpui::test]
fn grid_follows_live_thumb_size_and_density(cx: &mut TestAppContext) {
    let (handle, _requests) = configured(cx, r#"{"preview":{"thumbSize":"medium"}}"#);
    let columns = |shell: &crate::state::Shell| {
        let host = shell.panes[0].as_ref().unwrap();
        let grid = host.grid.as_ref().unwrap();
        let layout = grid.view.layout(Shown::All(host.pane.held.total));
        (grid.view.thumb, grid.view.density, layout.columns)
    };
    let before = handle.update(cx, |shell, _, _| columns(shell)).unwrap();
    assert_eq!((before.0, before.1), (ThumbSize::MEDIUM, Density::Compact));
    handle
        .update(cx, |shell, window, cx| {
            let data = flea::uistate::from_file(
                r#"{"preview":{"thumbSize":"largest"},"density":"comfortable"}"#,
            );
            shell.apply_settings(data, window, cx);
        })
        .unwrap();
    frame(cx, handle);
    let after = handle.update(cx, |shell, _, _| columns(shell)).unwrap();
    assert_eq!(after.0, ThumbSize::named("largest"));
    assert_eq!(after.1, Density::Comfortable);
    assert!(
        after.2 < before.2,
        "bigger tiles fit fewer columns: {before:?} {after:?}"
    );
}

#[gpui::test]
fn a_remembered_list_view_on_arrival_parks_the_grid(cx: &mut TestAppContext) {
    let (handle, _requests) = configured(cx, r#"{"view":"grid","rememberViewPerFolder":true}"#);
    handle
        .update(cx, |shell, window, cx| {
            let path = shell.panes[0].as_ref().unwrap().path.clone();
            let data = flea::uistate::from_file(&format!(
                r#"{{"view":"grid","rememberViewPerFolder":true,"folderViews":{{"{path}":"list"}}}}"#
            ));
            shell.apply_settings(data, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.grid.as_mut().unwrap().refusal = "stale".into();
            shell.settings.listed_paths[0] = String::new();
            shell.settings_folder_arrived(window, cx);
            assert_eq!(shell.view, crate::window::startup::View::List);
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            assert!(grid.refusal.is_empty(), "leaving Grid parks its surface");
        })
        .unwrap();
}
