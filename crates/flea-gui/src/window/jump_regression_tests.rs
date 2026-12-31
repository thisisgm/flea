//! Regression tests for fuzzy jump cursor safety, overlay lifecycle, focus/Escape, and Grid/Columns highlights.
use super::tests::{edit, frame, open, press, reply, Handle};
use crate::{
    columns::cache::{Row, Shaping, TrackCache},
    grid::{captions, tile},
    row::format::Words,
};
use flea::protocol::RowFacts;
use gpui::{font, px, TestAppContext};
use std::rc::Rc;

fn sample_names() -> Vec<String> {
    (0..12)
        .map(|at| {
            if at % 3 == 0 {
                format!("note-{at}.txt")
            } else {
                format!("zz-{at}.bin")
            }
        })
        .collect()
}

fn rows_json(listing: usize, names: &[String]) -> String {
    let rows = names
        .iter()
        .map(|n| format!(r#"{{"n":"{n}","d":false,"s":1,"m":0,"p":33188,"i":"text-plain"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#)
}

fn open_sample(
    cx: &mut TestAppContext,
) -> (Handle, impl FnMut() -> Option<String> + use<>, Vec<String>) {
    let (handle, mut read) = open(cx);
    let names = sample_names();
    edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_mut().unwrap().pane.held = Rc::new(crate::pane::Held {
            listing: 2,
            total: names.len(),
            start: 0,
            rows: names
                .iter()
                .map(|name| RowFacts {
                    name: name.clone(),
                    ..Default::default()
                })
                .collect(),
        });
    });
    frame(cx, handle);
    while read().is_some() {}
    (handle, read, names)
}

fn stand_jump(cx: &mut TestAppContext, handle: Handle) {
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":12,"rows":[0,3,6,9],"best":0,"listing":2,"ms":0.1}"#,
    );
    press(cx, handle, "enter", None, false, false);
}

#[gpui::test]
fn reread_and_sort_under_standing_jump_keep_cursor(cx: &mut TestAppContext) {
    let (handle, mut read, before) = open_sample(cx);
    stand_jump(cx, handle);
    press(cx, handle, "n", Some("n"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let row = host.pane.cursor;
        assert_eq!(row, 6);
        host.input.selection.only(&mut host.selected, row);
    });
    // Re-read drops row 1 so note-6.txt moves from row 6 to row 5.
    edit(cx, handle, |shell, window, cx| {
        shell.transfer_refresh(0, window, cx)
    });
    while read().is_some() {}
    let after: Vec<String> = before
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 1)
        .map(|(_, n)| n.clone())
        .collect();
    reply(cx, handle, r#"{"t":"listed","path":"/files","n":11}"#);
    reply(cx, handle, &rows_json(3, &after));
    frame(cx, handle);
    let sent: Vec<String> = std::iter::from_fn(&mut read)
        .filter(|l| l.contains("fuzzyjump"))
        .collect();
    let id = flea::jsondoc::parse(sent.last().expect("re-asked"))
        .unwrap()
        .get("id")
        .and_then(flea::jsondoc::Json::as_f64)
        .unwrap() as u64;
    let before_reply = edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.pane.cursor, host.selected.clone())
    });
    assert_eq!(before_reply.0, 5);
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":{id},"query":"n","n":11,"rows":[0,2,5,8],"best":0,"listing":3,"ms":0.1}}"#
        ),
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            (host.pane.cursor, host.selected.clone()),
            before_reply,
            "re-read answer must not hijack cursor or selection"
        );
        assert_eq!(host.jump.matches(3).as_deref(), Some(&[0, 2, 5, 8][..]));
    });

    // Reverse sort changes listing to 4; re-asked answer updates matches without moving cursor.
    let mut rev = after;
    rev.reverse();
    reply(cx, handle, r#"{"t":"listed","path":"/files","n":11}"#);
    reply(cx, handle, &rows_json(4, &rev));
    frame(cx, handle);
    let sent: Vec<String> = std::iter::from_fn(&mut read)
        .filter(|l| l.contains("fuzzyjump"))
        .collect();
    let id = flea::jsondoc::parse(sent.last().expect("re-asked on sort"))
        .unwrap()
        .get("id")
        .and_then(flea::jsondoc::Json::as_f64)
        .unwrap() as u64;
    let before_sort_cursor = edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().pane.cursor
    });
    reply(
        cx,
        handle,
        &format!(
            r#"{{"t":"fuzzyjumped","id":{id},"query":"n","n":11,"rows":[2,5,8,10],"best":0,"listing":4,"ms":0.1}}"#
        ),
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, before_sort_cursor);
        assert_eq!(host.jump.matches(4).as_deref(), Some(&[2, 5, 8, 10][..]));
    });
}

#[gpui::test]
fn late_answer_after_cursor_move_lands_matches_without_moving_cursor(cx: &mut TestAppContext) {
    let (handle, _read, _) = open_sample(cx);
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "n", Some("n"), false, false);
    press(cx, handle, "enter", None, false, false);
    for _ in 0..5 {
        press(cx, handle, "down", None, false, false);
    }
    let moved = edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().pane.cursor
    });
    assert_eq!(moved, 5);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"n","n":12,"rows":[0,3,6,9],"best":0,"listing":2,"ms":0.1}"#,
    );
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 5);
        assert_eq!(host.jump.matches(2).as_deref(), Some(&[0, 3, 6, 9][..]));
    });
}

#[gpui::test]
fn tag_search_and_tab_change_close_standing_jump_and_clear_strip(cx: &mut TestAppContext) {
    let (handle, _read, _) = open_sample(cx);
    stand_jump(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        shell.search_tag(0, "red", window, cx)
    });
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.jump.owner.up());
        assert!(host.jump.strip.borrow().input.is_none());
        assert!(shell.slots.strips[0].is_none());
    });

    let (handle, _read, _) = open_sample(cx);
    stand_jump(cx, handle);
    edit(cx, handle, |shell, window, cx| {
        shell.strip.notice[0].drop_overlay = true;
        shell.reset_tab_overlays(window, cx);
    });
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.jump.owner.up());
        assert!(host.jump.strip.borrow().input.is_none());
        assert!(shell.slots.strips[0].is_none());
    });
}

#[gpui::test]
fn jump_focus_and_escape_precedence_match_filter(cx: &mut TestAppContext) {
    let (handle, _read, _) = open_sample(cx);
    press(cx, handle, ";", Some(";"), false, false);
    assert!(edit(cx, handle, |shell, _, _| shell.query_owns_pane_keys(0)));
    press(cx, handle, "escape", None, false, false);
    assert!(!edit(cx, handle, |shell, _, _| shell.query_owns_pane_keys(0)));

    stand_jump(cx, handle);
    edit(cx, handle, |shell, _, cx| {
        shell.status_messages(cx, |m, now| {
            m.say(
                "boom",
                true,
                "",
                flea::ui_logic_status_feedback::status::Hint::None,
                now,
            )
        })
    });
    press(cx, handle, "escape", None, false, false);
    assert!(
        !edit(cx, handle, |shell, _, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .jump
            .owner
            .up()),
        "Escape clears standing jump before status error"
    );
}

#[gpui::test]
fn grid_and_columns_mark_only_jump_matches_and_bold_all_runs(cx: &mut TestAppContext) {
    let handle = cx.add_window(|_, _| gpui::Empty);
    handle
        .update(cx, |_, window, _| {
            let face = font("JetBrains Mono");
            let tile_shaping = tile::Shaping {
                listing: 1,
                font: face.clone(),
                size: px(12.),
                scale: 1.,
            };
            let mjf = RowFacts {
                name: "my_jump_file.rs".into(),
                ..Default::default()
            };
            let prepared_tile = tile::prepare(&mjf, 32, 2, &tile_shaping, window);
            let marks = captions::caption_marks(&prepared_tile.caption, "mjf");
            assert_eq!(marks.len(), 3);
            let spans: Vec<(usize, usize)> =
                marks.iter().map(|m| (m.run.start, m.run.end)).collect();
            let runs = crate::columns::cache::bold_runs(&prepared_tile.caption, &spans, &face);
            let bold_runs: Vec<usize> = runs
                .iter()
                .filter(|r| r.font.weight == gpui::FontWeight::BOLD)
                .map(|r| r.len)
                .collect();
            assert_eq!(
                bold_runs,
                vec![1, 1, 1],
                "all 3 matched letters on line 0 must keep their own bold run"
            );
            let bolded = tile::bold(&prepared_tile, &marks, &tile_shaping, window);
            assert!(bolded[0].is_some());

            // Columns: gap letters are not washed, and non-matching typo row is ignored under jump_matches.
            let mut cache = TrackCache::default();
            let col_shaping = Shaping {
                font: face.clone(),
                body: px(13.),
                caption: px(11.),
                plain_cells: 32,
                chevron_cells: 28,
                clip_cells: 2,
                size: true,
                size_fit_limit: None,
                languages: false,
                scale: 1.,
                words: Rc::new(Words::default()),
                locating: false,
                query: "mjf".into(),
                jump_matches: Some(Rc::from([0usize])),
            };
            cache.begin(&col_shaping, 8);
            let hit = cache.get(0, Row::Listing(&mjf), false, None, &col_shaping, window);
            assert_eq!(
                hit.washes(false, false).len(),
                3,
                "Columns must wash individual matched letters, not unmatched gaps"
            );

            let cfg_shaping = Shaping {
                query: "config".into(),
                jump_matches: Some(Rc::from([0usize])),
                ..col_shaping
            };
            cache.begin(&cfg_shaping, 8);
            let exact = RowFacts {
                name: "config.toml".into(),
                ..Default::default()
            };
            let typo = RowFacts {
                name: "cnofig.txt".into(),
                ..Default::default()
            };
            let p0 = cache.get(0, Row::Listing(&exact), false, None, &cfg_shaping, window);
            let p1 = cache.get(1, Row::Listing(&typo), false, None, &cfg_shaping, window);
            assert!(!p0.washes(false, false).is_empty());
            assert!(
                p1.washes(false, false).is_empty(),
                "Columns must not highlight a typo row excluded from jump_matches"
            );
        })
        .unwrap();
}

#[gpui::test]
fn grid_view_excludes_non_matching_typo_rows_from_jump_highlights(cx: &mut TestAppContext) {
    let (handle, mut read) = open(cx);
    edit(cx, handle, |shell, window, cx| {
        shell.set_view(crate::window::startup::View::Grid, window, cx);
        shell.panes[0].as_mut().unwrap().pane.held = Rc::new(crate::pane::Held {
            listing: 2,
            total: 2,
            start: 0,
            rows: vec![
                RowFacts {
                    name: "config.toml".into(),
                    ..Default::default()
                },
                RowFacts {
                    name: "cnofig.txt".into(),
                    ..Default::default()
                },
            ],
        });
    });
    frame(cx, handle);
    while read().is_some() {}
    press(cx, handle, ";", Some(";"), false, false);
    press(cx, handle, "c", Some("c"), false, false);
    reply(
        cx,
        handle,
        r#"{"t":"fuzzyjumped","id":1,"query":"c","n":2,"rows":[0],"best":0,"listing":2,"ms":0.1}"#,
    );
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let grid = host.grid.as_ref().expect("grid host");
        let state = grid.state.borrow();
        let drawn = state.drawn();
        let d0 = drawn.iter().find(|d| d.listing == 0).expect("row 0");
        let d1 = drawn.iter().find(|d| d.listing == 1).expect("row 1");
        assert!(d0.bold || d0.washes.as_deref().is_some_and(|w| !w.is_empty()));
        assert!(
            !d1.bold && d1.washes.as_deref().is_none_or(<[_]>::is_empty),
            "Grid must not highlight a row absent from jump_matches"
        );
    });
}

#[path = "jump_refresh_steps_tests.rs"]
mod refresh_steps;
