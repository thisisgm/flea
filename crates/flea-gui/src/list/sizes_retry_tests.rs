use super::{settle::*, *};
use crate::{backend::Event, window::navigate::Step};

#[gpui::test]
fn final_row_cancel_retries_the_inversion_on_the_same_listing(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.sizes.waiting.push(2);
            host.sizes.sizes.applied(&[2]);
            invert(shell, 3, window, cx);
            assert!(sorts(&mut lines).is_empty());
            let host = shell.panes[0].as_mut().unwrap();
            host.drawn_list = false;
            host.sizes.key = None;
            shell.sync_list_sizes(0, window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.sizes.waiting.is_empty());
            assert!(!host.sizes.dir_sizes().has_pending());
            assert_eq!(host.sizes.cancels, 1);
        })
    });
    cx.run_until_parked();
    let sent = sorts(&mut lines);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].get("anchor").and_then(|value| value.as_str()),
        Some("/files/small")
    );
}

fn unsorted() -> Vec<RowFacts> {
    vec![row("small", true, 1), row("large", true, 2)]
}

#[gpui::test]
fn same_folder_refresh_retries_after_a_landed_or_failed_correction(cx: &mut TestAppContext) {
    for failed in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                invert(shell, 3, window, cx);
                assert_eq!(sorts(&mut lines).len(), 1);
                if failed {
                    shell.receive(
                        0,
                        Event::Refused {
                            operation: "sort".into(),
                            path: PATH.into(),
                            message: "refused".into(),
                            mode: 0,
                        },
                        window,
                        cx,
                    );
                } else {
                    landed(shell, 4, 2, unsorted(), window, cx);
                    mark_waiting(shell, window, cx);
                    invert(shell, 4, window, cx);
                }
                assert!(sorts(&mut lines).is_empty());
                assert_eq!(shell.step(0, Step::Refresh(None), window, cx), Ok(true));
                landed(shell, 5, 2, unsorted(), window, cx);
                mark_waiting(shell, window, cx);
                invert(shell, 5, window, cx);
                assert_eq!(sorts(&mut lines).len(), 1);
            })
        });
    }
}

#[gpui::test]
fn paths_cannot_start_a_sort_after_path_listing_or_direction_drift(cx: &mut TestAppContext) {
    for drift in [0, 1, 2] {
        let (backend, mut lines) = Backend::test_lines();
        let mut cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                set_total(&mut host.pane, 20);
                *host.selected = vec![9];
                invert(shell, 3, window, cx);
                assert_eq!(paths_before_sort(&mut lines).len(), 1);
                let host = shell.panes[0].as_mut().unwrap();
                match drift {
                    0 => {
                        let held = host.pane.held.clone();
                        host.pane = crate::pane::Pane::new("/elsewhere".into(), 620.);
                        host.pane.held = held;
                    }
                    1 => {
                        host.pane.held = std::rc::Rc::new(Held {
                            listing: 4,
                            total: 20,
                            start: 0,
                            rows: unsorted(),
                        });
                    }
                    _ => host.nav.order.desc = false,
                }
                shell.receive(0, Event::Paths(vec!["/files/away".into()]), window, cx);
                assert!(sorts(&mut lines).is_empty());
                assert!(!shell.panes[0].as_ref().unwrap().nav.gate.paths_pending);
            })
        });
    }
}

#[gpui::test]
fn sort_refusal_can_drop_an_anchor_still_waiting_on_paths(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            set_total(&mut host.pane, 20);
            *host.selected = vec![9];
            invert(shell, 3, window, cx);
            assert_eq!(paths_before_sort(&mut lines).len(), 1);
            shell.receive(
                0,
                Event::Refused {
                    operation: "sort".into(),
                    path: PATH.into(),
                    message: "refused".into(),
                    mode: 0,
                },
                window,
                cx,
            );
            shell.receive(0, Event::Paths(vec!["/files/away".into()]), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(!host.nav.busy(&host.pane));
            assert!(sorts(&mut lines).is_empty());
        })
    });
}

#[gpui::test]
fn ask_list_sizes_retries_when_its_last_waiting_row_is_cancelled(cx: &mut TestAppContext) {
    use super::super::super::Key;
    let (backend, mut lines) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            shell.view = crate::window::startup::View::List;
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.sizes.waiting.push(2);
            host.sizes.sizes.applied(&[2]);
            invert(shell, 3, window, cx);
        })
    });
    cx.run_until_parked();
    assert!(sorts(&mut lines).is_empty());
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let geometry = shell.geometry(window);
            let host = shell.panes[0].as_mut().unwrap();
            host.drawn_list = false;
            let key = Key::read(
                host,
                geometry.panes[0],
                false,
                shell.slots.strip_height_for(0),
                &shell.launch.settings.data,
            );
            host.sizes.key = Some(key.clone());
            shell.ask_list_sizes(0, key, window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.sizes.waiting.is_empty());
            assert_eq!(host.sizes.cancels, 1);
        })
    });
    cx.run_until_parked();
    assert_eq!(sorts(&mut lines).len(), 1);
}
