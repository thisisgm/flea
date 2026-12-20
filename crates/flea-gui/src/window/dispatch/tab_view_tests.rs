use super::super::test_shell::{land_on, open_with, sent};
use super::{close, home, land, read, row, two_tabs};
use crate::backend::{Event, Located};
use crate::{state::Shell, window::startup::View};
use gpui::{Entity, TestAppContext, VisualTestContext};

// Pane.qml adoptView (EY-442): returning to a tab stores its view for the next launch.
#[gpui::test]
fn a_tab_brought_back_makes_its_view_the_stored_view(cx: &mut TestAppContext) {
    let (shell, cx) = two_tabs(cx, "default");
    let stored = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            shell
                .read(cx)
                .launch
                .settings
                .data
                .get("view")
                .and_then(flea::jsondoc::Json::as_str)
                .map(str::to_owned)
        })
    };
    let step = |shell: &Entity<Shell>, cx: &mut VisualTestContext, action: &str| {
        cx.update(|window, cx| {
            shell.update(
                cx,
                |shell, cx| assert!(shell.tab_action(action, window, cx)),
            )
        });
    };
    let choose = |shell: &Entity<Shell>, cx: &mut VisualTestContext, view| {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.choose_settings_view(view, window, cx))
        });
    };
    step(&shell, cx, "tabPrevious");
    land(&shell, cx, "/files", home(), 3);
    choose(&shell, cx, View::Grid);
    step(&shell, cx, "tabNext");
    land(&shell, cx, "/files/alpha", vec![row("inner", true)], 4);
    choose(&shell, cx, View::List);
    assert_eq!(stored(&shell, cx).as_deref(), Some("list"));
    step(&shell, cx, "tabPrevious");
    land(&shell, cx, "/files", home(), 5);
    assert_eq!(read(&shell, cx, "viewMode", &[]), "grid");
    assert_eq!(stored(&shell, cx).as_deref(), Some("grid"));
    close(&shell, cx);
}

#[gpui::test]
fn adopting_the_default_list_view_does_not_reapply_settings(cx: &mut TestAppContext) {
    let (shell, cx) = two_tabs(cx, "vim");
    let revision = shell.update(cx, |shell, _| {
        let flea::jsondoc::Json::Obj(fields) = &mut shell.launch.settings.data else {
            panic!("settings is an object");
        };
        fields.retain(|(name, _)| name != "view");
        shell.settings.revision
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.tab_action("tabPrevious", window, cx));
        })
    });
    land(&shell, cx, "/files", home(), 3);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.view, View::List);
        assert_eq!(shell.settings.revision, revision);
        assert!(shell.launch.settings.data.get("view").is_none());
    });
    close(&shell, cx);
}

#[gpui::test]
fn returning_to_a_tab_keeps_the_named_rows_screen_line(cx: &mut TestAppContext) {
    for locate in [false, true] {
        let (shell, cx) = open_with(cx, r#""view":"list","keepScreenLine":true"#, None);
        let rows_named = |count| {
            (0..count)
                .map(|i| row(&format!("{i:06}"), false))
                .collect::<Vec<_>>()
        };
        let mut rows = rows_named(240);
        land(&shell, cx, "/files", rows.clone(), 1);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let pane = &mut shell.panes[0].as_mut().unwrap().pane;
                pane.cursor = 100;
                pane.scroll_to(95. * pane.row_height());
                shell.open_tab(0, "/files/alpha".into(), window, cx);
            })
        });
        land(&shell, cx, "/files/alpha", vec![row("inner", true)], 2);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                assert!(shell.tab_action("tabPrevious", window, cx))
            })
        });

        // The saved name moved, either within the first reply's window or past it.
        let (total, index) = if locate {
            let first = shell.read_with(cx, |shell, _| {
                let pane = &shell.panes[0].as_ref().unwrap().pane;
                pane.swap.pending.as_ref().unwrap().first
            });
            rows = rows_named(first);
            rows[100] = row("replacement", false);
            (first + 100, first + 10)
        } else {
            rows.swap(100, 130);
            (rows.len(), 130)
        };
        land_on(&shell, cx, 0, "/files", rows, total, 3);
        assert_eq!(
            sent()
                .iter()
                .any(|line| line.contains(r#""c":"locate","path":"/files/000100""#)),
            locate
        );
        if locate {
            cx.update(|window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.receive(
                        0,
                        Event::Located(Located {
                            directory: "/files".into(),
                            path: "/files/000100".into(),
                            index: i64::try_from(index).unwrap(),
                            id: None,
                            transfer: 0,
                            ok: true,
                            matches: Vec::new(),
                        }),
                        window,
                        cx,
                    );
                })
            });
        }
        shell.read_with(cx, |shell, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert_eq!(pane.cursor, index);
            assert_eq!(pane.scroll_y, (index - 5) as f32 * pane.row_height());
        });
        close(&shell, cx);
    }
}
