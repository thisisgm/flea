//! The services Frame 1 does not draw start once, after it or after its fallback.
use super::*;
use crate::{
    backend::Backend,
    window::{
        locale::Snapshot,
        startup::{Arguments, Launch, Settings},
        startup_work::StartupWork,
    },
};
use std::sync::Arc;

fn waiting_window(cx: &mut gpui::TestAppContext) -> gpui::WindowHandle<Shell> {
    let launch = Launch::resolve(
        Settings::from_json(flea::jsondoc::Json::Null),
        Arguments {
            path: Some("/files".into()),
            select: None,
        },
        "/files",
    );
    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (_ipc_tx, ipc_rx) = async_channel::bounded(1);
    cx.executor().allow_parking();
    Backend::test_scope(cx);
    cx.update(crate::state::constructor_fixture::isolated_services);
    cx.add_window(|window, cx| {
        Shell::new_with_work(launch, StartupWork::default(), locale, ipc_rx, window, cx)
    })
}

#[gpui::test]
fn services_wait_for_the_first_frame_and_start_once(cx: &mut gpui::TestAppContext) {
    let window = waiting_window(cx);
    window
        .update(cx, |shell, window, cx| {
            assert_eq!(shell.first_frame, FirstFrame::Waiting);
            assert!(
                shell.trash.is_none(),
                "the Trash pane mounted before Frame 1"
            );
            assert!(
                crate::g2::plugins::file_icons::is_owner(cx.entity_id(), cx),
                "a folder icon answered before Frame 1 could not wake the window"
            );
            shell.start_after_first_frame(window, cx);
            assert_eq!(shell.first_frame, FirstFrame::Presented);
            let mounted = shell.trash.as_ref().expect("Trash mounts after Frame 1");
            let first = mounted.pane.entity_id();
            shell.start_after_first_frame(window, cx);
            let again = shell.trash.as_ref().map(|host| host.pane.entity_id());
            assert_eq!(again, Some(first), "the services started twice");
        })
        .unwrap();
}

#[gpui::test]
fn a_window_that_never_presents_starts_its_services_from_the_fallback(
    cx: &mut gpui::TestAppContext,
) {
    let window = waiting_window(cx);
    window
        .update(cx, |_, window, cx| arm(&cx.entity(), window, cx))
        .unwrap();
    let first_frame =
        |cx: &mut gpui::TestAppContext| window.update(cx, |shell, _, _| shell.first_frame).unwrap();
    cx.executor()
        .advance_clock(SERVICES_FALLBACK - Duration::from_millis(1));
    assert_eq!(first_frame(cx), FirstFrame::Waiting);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(first_frame(cx), FirstFrame::Presented);
}
