use super::*;
use flea::ui_logic_file_search::{ContentsMatch, ContentsMatches};

fn producer(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: String) {
    receive(shell, cx, Backend::test_reply_line(&line));
}

fn contents(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    start: usize,
    count: usize,
    operable: bool,
    matching: bool,
) {
    producer(
        shell,
        cx,
        ContentsMatches {
            r#gen: 1,
            listing: 11,
            start,
            matches: (start..start + count)
                .map(|index| {
                    let path = if matching || index != 0 {
                        item(index).name
                    } else {
                        "wrong.png".into()
                    };
                    ContentsMatch {
                        row: index,
                        path_bytes: path.as_bytes().to_vec(),
                        path,
                        line_no: 1,
                        line: "needle".into(),
                        operable,
                    }
                })
                .collect(),
        }
        .line(),
    );
}

fn search(shell: &Entity<Shell>, cx: &mut VisualTestContext, total: usize, content: bool) {
    cx.simulate_keystrokes(if content { "ctrl-g n" } else { "f n" });
    let first = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .pane
            .swap
            .search_first
            .unwrap()
            .1
    });
    if content {
        contents(shell, cx, 0, first, true, true);
    }
    producer(
        shell,
        cx,
        format!(r#"{{"t":"listed","path":"/files","n":{total},"gen":1}}"#),
    );
    supply_rows(shell, cx, Some(1), 0, first, 11);
    producer(
        shell,
        cx,
        format!(
            r#"{{"t":"searched","n":{total},"scanned":9,"ms":1,"cancelled":false,"gen":1,"walking":false}}"#
        ),
    );
    draw(cx);
}

#[gpui::test]
fn kept_cursor_enter_through_the_search_and_live_filter_query_owners(cx: &mut TestAppContext) {
    for filter in [false, true] {
        let (shell, visual, _, _keep) = shell(cx);
        let _read = keep(&shell, visual);
        if filter {
            reload_folder(&shell, visual, TOTAL);
            visual.simulate_keystrokes("/ n");
            let matches = (0..TOTAL)
                .map(|index| index.to_string())
                .collect::<Vec<_>>()
                .join(",");
            producer(
                &shell,
                visual,
                format!(
                    r#"{{"t":"filtered","id":1,"query":"n","n":{TOTAL},"rows":[{matches}],"ms":0.010,"listing":2}}"#
                ),
            );
        } else {
            search(&shell, visual, TOTAL, false);
        }
        draw(visual);
        scroll(&shell, visual, f32::MAX);
        let generation = (!filter).then_some(1);
        answer_window(&shell, visual, generation, TOTAL);
        assert_evicted(&shell, visual);
        assert!(shell.read_with(visual, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            if filter {
                host.filter.owner.typing()
            } else {
                host.search.owner.typing()
            }
        }));

        visual.simulate_keystrokes("enter");
        assert!(shell.read_with(visual, |shell, _| shell.open_selection_parked(0)));
        answer_window(&shell, visual, generation, TOTAL);
        assert_eq!(launched(), ["/files/first.png"]);
        assert!(!shell.read_with(visual, |shell, _| shell.open_selection_parked(0)));
        quit(&shell, visual);
    }
}

#[gpui::test]
fn kept_cursor_contents_enter_refetches_evicted_metadata_and_validates_the_exact_result(
    cx: &mut TestAppContext,
) {
    let total = 1500;
    for (operable, matching) in [(true, true), (false, true), (true, false)] {
        let (shell, visual, _, _keep) = shell(cx);
        let _read = keep(&shell, visual);
        search(&shell, visual, total, true);
        visual.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.commit_search_typing(0, window, cx))
        });
        for y in [18_000., f32::MAX] {
            scroll(&shell, visual, y);
            let WindowRequest { start, count, .. } = request(&shell, visual);
            contents(&shell, visual, start, count.min(total - start), true, true);
            answer_window(&shell, visual, Some(1), total);
        }
        assert_evicted(&shell, visual);
        shell.read_with(visual, |shell, _| {
            let owner = &shell.panes[0].as_ref().unwrap().search.owner;
            assert!(!owner.typing());
            assert!(owner.matches.line(11, 0).is_none());
        });

        visual.simulate_keystrokes("enter");
        let WindowRequest { start, count, .. } = request(&shell, visual);
        assert_eq!(start, 0);
        contents(&shell, visual, start, count, operable, matching);
        answer_window(&shell, visual, Some(1), total);
        if operable && matching {
            assert_eq!(launched(), ["/files/first.png"]);
        } else {
            assert!(launched().is_empty());
        }
        assert!(!shell.read_with(visual, |shell, _| shell.open_selection_parked(0)));
        quit(&shell, visual);
    }
}
