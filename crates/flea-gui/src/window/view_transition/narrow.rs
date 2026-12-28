//! The narrow window at large text keeps what tells one file from another: endings in Columns, a whole count, a whole query.
use super::rig::{Place, Rig, Sidebar, SIZES};
use crate::{
    backend::Backend,
    columns::geometry::Slot,
    list::bench::real_cx,
    state::Shell,
    window::{
        dispatch::test_shell::{land, row},
        startup::View,
    },
};
use gpui::TestAppContext;

fn labels(rig: &mut Rig, count: usize) -> Vec<String> {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let painter = columns.painters.get(Slot::Active).unwrap().borrow();
        (0..count)
            .map(|at| painter.drawn_label(at).expect("a drawn row"))
            .collect()
    })
}

/// A Columns name keeps its ending beside the right edge, on the cursor's row and its chevron too.
#[test]
fn narrow_columns_keep_the_names_endings_at_large_text() {
    let mut cx = real_cx();
    let mut rig = Rig::new(&mut cx, SIZES[0]);
    let names = ["Folder number 02", "quarterly-plan.txt", "report-2024.txt"];
    let rows = names.map(|name| row(name, name.starts_with("Folder")));
    let (shell, cx) = (rig.shell.clone(), &mut *rig.cx);
    land(&shell, cx, "/files", rows.to_vec(), 3);
    rig.view(View::Columns);
    rig.text(20);
    for cursor in 0..names.len() {
        rig.edit(|shell, _, cx| {
            shell.panes[0].as_mut().unwrap().pane.cursor = cursor;
            cx.notify();
        });
        rig.paint();
        for (name, label) in names.iter().zip(labels(&mut rig, names.len())) {
            let end = &name[name.len() - 3..];
            assert!(
                label.ends_with(end.trim_start()),
                "cursor {cursor}: {name} reads {label}"
            );
            assert!(label.chars().count() >= 7, "cursor {cursor}: {label}");
        }
    }
    rig.done();
}

fn active_scroll(rig: &mut Rig) -> f32 {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let painter = columns.painters.get(Slot::Active).unwrap().borrow();
        painter.drawn.as_ref().unwrap().scroll
    })
}

/// The last row under the cursor, with the list at the end of its scroll.
fn to_end(rig: &mut Rig) {
    rig.edit(|shell, _, cx| {
        let pane = &mut shell.panes[0].as_mut().unwrap().pane;
        assert!(pane.move_cursor(crate::list::pane::Move::End));
        pane.scroll_to(f32::MAX);
        cx.notify();
    });
    rig.paint();
}

/// A Dual filter's last rows, taken into Columns, stand where End puts them from the first Columns frame on.
#[gpui::test]
fn columns_after_a_dual_filter_ends_on_its_last_row(cx: &mut TestAppContext) {
    for text in [14, 17, 20] {
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.text(text);
        rig.view(View::Dual);
        rig.enter(Place::Filter, 0);
        rig.cx.simulate_keystrokes("e");
        rig.edit(|shell, window, cx| {
            let rows = (0..40).map(|at| at.to_string()).collect::<Vec<_>>().join(",");
            let line = format!(
                r#"{{"t":"filtered","id":1,"query":"e","n":40,"rows":[{rows}],"ms":0.01,"listing":2}}"#
            );
            shell.receive(0, Backend::test_reply_line(&line), window, cx);
        });
        rig.paint();
        to_end(&mut rig);
        let (cursor, scroll) = rig.edit(|shell, _, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            (pane.cursor, pane.scroll_y)
        });
        assert!(
            cursor == 39 && scroll > 0.,
            "text {text}: Dual stands on its last row: {cursor} {scroll}"
        );
        rig.edit(|shell, window, cx| {
            shell.apply_view(View::Columns, window, cx);
            cx.notify();
        });
        let entering = |shell: &mut Shell| {
            let host = shell.panes[0].as_mut().unwrap();
            std::mem::take(&mut host.columns.as_mut().unwrap().entering)
        };
        let shell = rig.shell.clone();
        // The hold ends and exactly one frame draws: a second frame would clamp the scroll and hide the gap.
        let held = rig.cx.update(|window, cx| {
            let held = shell.update(cx, |shell, _| entering(shell));
            window.refresh();
            window.draw(cx).clear(cx);
            held
        });
        assert!(
            held,
            "text {text}: Columns waits for its columns on the List"
        );
        let first = active_scroll(&mut rig);
        to_end(&mut rig);
        let end = active_scroll(&mut rig);
        assert!(end > 0., "text {text}: the listing is longer than its pane");
        assert_eq!(first, end, "text {text}: the first Columns frame, then End");
        rig.done();
    }
}

/// The strip as drawn: the query's box and run widths, the scope's width, and the count's glyphs.
fn strip(rig: &mut Rig, query: &str, total: usize) -> (f32, f32, f32, usize) {
    rig.edit(|shell, _, cx| {
        let search = &mut shell.panes[0].as_mut().unwrap().search;
        search.owner.session.query = query.to_owned();
        search.owner.session.total = total;
        search.owner.session.running = false;
        let mut entry = search.owner.entry.borrow_mut();
        let all = 0..entry.text.len();
        entry.replace(Some(all), query);
        drop(entry);
        cx.notify();
    });
    rig.draw();
    rig.edit(|shell, _, _| {
        let strip = shell.panes[0].as_ref().unwrap().search.strip.borrow();
        let prepared = strip.prepared.as_ref().expect("the strip is shaped");
        let field = strip.edit.bounds.get().expect("the query is a live field");
        let note = prepared.note.line();
        (
            f32::from(field.size.width),
            f32::from(prepared.query.line().width),
            prepared.boxes.scope_w,
            note.runs.iter().map(|run| run.glyphs.len()).sum(),
        )
    })
}

/// The count reads "12 found", "12" or nothing, and an eight-letter query stands whole beside it.
#[test]
fn a_narrow_search_strip_cuts_no_word_and_no_short_query() {
    for (window, sidebar) in [
        (SIZES[0], Sidebar::Docked),
        (SIZES[0], Sidebar::Hidden),
        (SIZES[1], Sidebar::Docked),
    ] {
        let mut cx = real_cx();
        let mut rig = Rig::new(&mut cx, window);
        rig.sidebar(sidebar);
        for text in [9, 14, 17, 20] {
            rig.text(text);
            for view in [View::List, View::Dual] {
                rig.view(view);
                rig.enter(Place::Search, 0);
                for (total, words, number) in [(3, 7, 1), (12, 8, 2), (1234, 11, 5)] {
                    let at = format!("{window:?} {sidebar:?} text {text} {view:?} {total}");
                    let (field, query, _, glyphs) = strip(&mut rig, "report-1", total);
                    assert!(
                        [words, number, 0].contains(&glyphs),
                        "{at}: a count of {glyphs} glyphs is cut"
                    );
                    if view == View::List {
                        assert!(field + 0.5 >= query, "{at}: {query} px in {field}");
                    }
                }
                rig.leave(Place::Search, 0);
            }
        }
        rig.done();
    }
}

/// A folder too deep for the narrow strip shows no path at all, and none of it is cut to size first.
#[test]
fn a_deep_folder_leaves_a_narrow_strip_without_a_stub() {
    let mut cx = real_cx();
    let mut rig = Rig::new(&mut cx, SIZES[0]);
    rig.text(20);
    rig.enter(Place::Search, 0);
    rig.edit(|shell, _, _| {
        shell.panes[0].as_mut().unwrap().path = format!("/{}", "deep/".repeat(410));
    });
    let (field, query, scope, _) = strip(&mut rig, "report-1", 12);
    assert!(field + 0.5 >= query, "{query} px in {field}");
    assert_eq!(scope, 0., "the path has no room");
    rig.edit(|shell, _, _| {
        let strip = shell.panes[0].as_ref().unwrap().search.strip.borrow();
        let prepared = strip.prepared.as_ref().unwrap();
        assert_eq!(prepared.scope_text, "", "a path nobody sees is not cut");
    });
    rig.done();
}

/// A query longer than its field scrolls to its end by whole characters, so its first drawn letter is never sliced.
#[test]
fn a_scrolled_query_starts_on_a_whole_letter() {
    let mut cx = real_cx();
    let mut rig = Rig::new(&mut cx, SIZES[0]);
    let long = "a query longer than any pane ".repeat(4);
    for text in [9, 14, 17, 20] {
        rig.text(text);
        rig.enter(Place::Search, 0);
        strip(&mut rig, &long, 12);
        rig.edit(|shell, _, _| {
            let strip = shell.panes[0].as_ref().unwrap().search.strip.borrow();
            let line = strip.edit.line.borrow();
            let run = line.run.as_ref().expect("the query is shaped").line();
            let mut starts = run.runs.iter().flat_map(|run| &run.glyphs);
            assert!(
                f32::from(line.scroll) > 0.,
                "text {text}: the query scrolls"
            );
            assert!(
                starts.any(|glyph| f32::from(glyph.position.x - line.scroll).abs() < 0.01),
                "text {text}: {:?} is inside a letter",
                line.scroll
            );
        });
        rig.leave(Place::Search, 0);
    }
    rig.done();
}
