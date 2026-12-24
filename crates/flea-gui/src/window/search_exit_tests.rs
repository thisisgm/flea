//! A search's empty and exit frames: no folder hero under a walk, its headline through the hold, and whose scroll returns.
use super::grid_tests::answer_at;
use super::tests::{control_key, edit, frame, key, open, reply, Handle};
use crate::{backend::Event, pane::swap::HOLD_MS, window::navigate::Step};
use flea::protocol::{Reply, RowFacts};
use gpui::{TestAppContext, VisualTestContext};
use std::time::Duration;

const SCROLL: f32 = 200.;
const ROWS: usize = 400;
/// Past every listing number a search in these tests hands out.
const LANDED: usize = 1000;

/// What the pane's last frame showed for no rows: the search's headline and the folder's own empty hero.
fn heroes(cx: &mut TestAppContext, handle: Handle) -> (bool, bool) {
    frame(cx, handle);
    let empty = edit(cx, handle, |shell, _, cx| {
        shell.surfaces[0].layers(cx).0 || shell.slots.states[0].is_some()
    });
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    (visual.debug_bounds("no-match-hero").is_some(), empty)
}

fn tick(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(10));
    cx.run_until_parked();
}

fn generation(cx: &mut TestAppContext, handle: Handle) -> usize {
    edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().search.owner.session.r#gen as usize
    })
}

fn land(cx: &mut TestAppContext, handle: Handle, path: &str, first: &str) {
    edit(cx, handle, |shell, window, cx| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        let (listing, count) = (LANDED, pane.first_count().min(ROWS));
        let rows = (0..count)
            .map(|at| RowFacts {
                name: if at == 0 {
                    first.into()
                } else {
                    format!("row-{at:03}.txt")
                },
                ..Default::default()
            })
            .collect();
        for reply in [
            Reply::Listed {
                path: path.into(),
                total: ROWS,
            },
            Reply::Rows {
                start: 0,
                rows,
                listing,
            },
        ] {
            let event = Event::Session {
                generation: 0,
                reply,
            };
            shell.receive(0, event, window, cx);
        }
    });
    frame(cx, handle);
    cx.executor().advance_clock(Duration::from_millis(HOLD_MS));
    cx.run_until_parked();
    frame(cx, handle);
}

fn at(cx: &mut TestAppContext, handle: Handle) -> (String, f32) {
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.path.clone(), host.pane.scroll_y)
    })
}

fn scroll(cx: &mut TestAppContext, handle: Handle, to: f32) {
    edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_mut().unwrap().pane.scroll_to(to)
    });
    frame(cx, handle);
    assert_eq!(at(cx, handle).1, to);
}

/// A long folder scrolled down, then a search that found `names`.
/// The requests' reader rides along, because a pane whose backend stopped listening opens nothing.
fn searched(
    cx: &mut TestAppContext,
    names: &[&str],
) -> (Handle, impl FnMut() -> Option<String> + use<>) {
    let (handle, requests) = open(cx);
    frame(cx, handle);
    scroll(cx, handle, SCROLL);
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "n", Some("n"));
    let generation = generation(cx, handle);
    answer_at(cx, handle, generation, "/files", names);
    frame(cx, handle);
    (handle, requests)
}

#[gpui::test]
fn a_walk_and_its_exit_never_flash_the_empty_folder(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    frame(cx, handle);
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "n", Some("n"));
    let walk = generation(cx, handle);
    reply(
        cx,
        handle,
        0,
        &format!(r#"{{"t":"listed","path":"/files","n":0,"gen":{walk}}}"#),
    );
    edit(cx, handle, |shell, window, cx| {
        let reply = Reply::Rows {
            start: 0,
            listing: 20,
            rows: Vec::new(),
        };
        let event = Event::Session {
            generation: walk,
            reply,
        };
        shell.receive(0, event, window, cx)
    });
    for at in 0..20 {
        assert_eq!(heroes(cx, handle), (false, false), "walk frame {at}");
        tick(cx);
    }
    reply(
        cx,
        handle,
        0,
        &format!(
            r#"{{"t":"searched","n":0,"scanned":11,"ms":1,"cancelled":false,"gen":{walk},"walking":false}}"#
        ),
    );
    assert_eq!(heroes(cx, handle), (true, false), "the settled search");
    key(cx, handle, "escape", None);
    for at in 0..HOLD_MS / 10 {
        assert_eq!(heroes(cx, handle), (true, false), "exit frame {at}");
        tick(cx);
    }
    land(cx, handle, "/files", "row-000.txt");
    assert_eq!(heroes(cx, handle), (false, false), "the folder's rows");
}

/// Enough results to scroll, the first of them `first`.
fn many(first: &str) -> Vec<String> {
    (0..ROWS)
        .map(|at| match at {
            0 => first.into(),
            _ => format!("found-{at:03}.txt"),
        })
        .collect()
}

#[gpui::test]
fn a_search_left_by_escape_or_back_returns_to_its_folders_scroll_with_its_rows(
    cx: &mut TestAppContext,
) {
    for back in [false, true] {
        let names = many("n.txt");
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (handle, _requests) = searched(cx, &names);
        scroll(cx, handle, 60.);
        if back {
            edit(cx, handle, |shell, window, cx| {
                assert_eq!(shell.step(0, Step::Back, window, cx), Ok(true))
            });
        } else {
            key(cx, handle, "escape", None);
        }
        frame(cx, handle);
        assert_eq!(at(cx, handle).1, 60., "back {back}: the held results moved");
        land(cx, handle, "/files", "row-000.txt");
        assert_eq!(at(cx, handle), ("/files".into(), SCROLL), "back {back}");
    }
}

#[gpui::test]
fn a_folder_opened_from_a_search_starts_at_its_own_top(cx: &mut TestAppContext) {
    let names = many("nested");
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (handle, _requests) = searched(cx, &names);
    scroll(cx, handle, 60.);
    edit(cx, handle, |shell, window, cx| {
        assert_eq!(
            shell.step(0, Step::Open("/files/nested".into()), window, cx),
            Ok(true)
        );
    });
    frame(cx, handle);
    assert_eq!(
        at(cx, handle).1,
        0.,
        "the searched folder's scroll never lands on another folder's frames"
    );
    land(cx, handle, "/files/nested", "row-000.txt");
    assert_eq!(at(cx, handle), ("/files/nested".into(), 0.));
}

#[gpui::test]
fn a_reveal_lands_on_its_row_and_not_on_the_searched_folders_scroll(cx: &mut TestAppContext) {
    for (found, folder) in [("nested/n.txt", "/files/nested"), ("n.txt", "/files")] {
        let (handle, _requests) = searched(cx, &[found]);
        edit(cx, handle, |shell, window, cx| {
            shell.search_update(
                0,
                None,
                |search, host| assert!(search.action("reveal", host)),
                window,
                cx,
            )
        });
        land(cx, handle, folder, "n.txt");
        assert_eq!(at(cx, handle), (folder.into(), 0.), "{found}");
        edit(cx, handle, |shell, _, _| {
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 0, "{found}");
        });
    }
}

#[gpui::test]
fn erasing_a_search_over_an_empty_folder_keeps_its_empty_hero(cx: &mut TestAppContext) {
    let (handle, _requests) = open(cx);
    edit(cx, handle, |shell, window, cx| {
        assert_eq!(
            shell.step(0, Step::Open("/empty".into()), window, cx),
            Ok(true)
        );
        for reply in [
            Reply::Listed {
                path: "/empty".into(),
                total: 0,
            },
            Reply::Rows {
                start: 0,
                rows: Vec::new(),
                listing: 5,
            },
        ] {
            let event = Event::Session {
                generation: 0,
                reply,
            };
            shell.receive(0, event, window, cx);
        }
    });
    cx.executor().advance_clock(Duration::from_millis(HOLD_MS));
    cx.run_until_parked();
    assert_eq!(
        heroes(cx, handle),
        (false, true),
        "empty folder starts with EmptyHero"
    );
    key(cx, handle, "f", Some("f"));
    key(cx, handle, "x", Some("x"));
    let walk = generation(cx, handle);
    answer_at(cx, handle, walk, "/empty", &[]);
    assert_eq!(
        heroes(cx, handle),
        (true, false),
        "non-empty query shows no-match hero"
    );
    key(cx, handle, "backspace", None);
    let cleared = generation(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        for reply in [
            Reply::Listed {
                path: "/empty".into(),
                total: 0,
            },
            Reply::Rows {
                start: 0,
                rows: Vec::new(),
                listing: LANDED + 1,
            },
        ] {
            let event = Event::Session {
                generation: cleared,
                reply,
            };
            shell.receive(0, event, window, cx);
        }
    });
    assert_eq!(
        heroes(cx, handle),
        (false, true),
        "erased query over an empty folder restores EmptyHero"
    );
}

#[gpui::test]
fn erasing_a_contents_search_restores_empty_hero_and_folder_rows(cx: &mut TestAppContext) {
    use flea::ui_logic_file_search::Kind;
    for (folder, total, expect_empty) in [("/empty", 0usize, true), ("/files", 2usize, false)] {
        let (handle, mut read) = open(cx);
        let init_rows: Vec<RowFacts> = (0..total)
            .map(|at| RowFacts {
                name: format!("row-{at}.txt"),
                ..Default::default()
            })
            .collect();
        edit(cx, handle, |shell, window, cx| {
            assert_eq!(
                shell.step(0, Step::Open(folder.into()), window, cx),
                Ok(true)
            );
            for reply in [
                Reply::Listed {
                    path: folder.into(),
                    total,
                },
                Reply::Rows {
                    start: 0,
                    rows: init_rows.clone(),
                    listing: 5,
                },
            ] {
                shell.receive(
                    0,
                    Event::Session {
                        generation: 0,
                        reply,
                    },
                    window,
                    cx,
                );
            }
        });
        cx.executor().advance_clock(Duration::from_millis(HOLD_MS));
        cx.run_until_parked();
        assert_eq!(heroes(cx, handle), (false, expect_empty), "{folder} start");
        while read().is_some() {}
        control_key(cx, handle, "g");
        key(cx, handle, "x", Some("x"));
        let walk = generation(cx, handle);
        answer_at(cx, handle, walk, folder, &[]);
        assert_eq!(heroes(cx, handle), (true, false), "{folder} no-match");
        while read().is_some() {}
        key(cx, handle, "backspace", None);
        let cleared = generation(cx, handle);
        let sent: Vec<String> = std::iter::from_fn(&mut read).collect();
        assert_eq!(sent.len(), 2, "{folder}: {sent:?}");
        assert_eq!(
            flea::json::field_str(&sent[0], "c").as_deref(),
            Some("searchopen")
        );
        assert_eq!(
            flea::json::field_str(&sent[1], "c").as_deref(),
            Some("searchquery")
        );
        assert_eq!(
            flea::json::field_str(&sent[1], "query").as_deref(),
            Some("")
        );
        edit(cx, handle, |shell, window, cx| {
            for reply in [
                Reply::Listed {
                    path: folder.into(),
                    total,
                },
                Reply::Rows {
                    start: 0,
                    rows: init_rows,
                    listing: LANDED + 1,
                },
            ] {
                shell.receive(
                    0,
                    Event::Session {
                        generation: cleared,
                        reply,
                    },
                    window,
                    cx,
                );
            }
        });
        assert_eq!(
            heroes(cx, handle),
            (false, expect_empty),
            "{folder} restored"
        );
        edit(cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.search.owner.session.kind, Kind::Contents);
            assert_eq!(host.pane.held.total, total);
        });
    }
}
