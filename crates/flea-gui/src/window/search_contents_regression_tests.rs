//! G12 review regressions through the mounted search, painter and local opener.
use super::*;
use crate::g2::file_search::contents::BLOCK_H;
use gpui::{div, prelude::*, px, size, Context, IntoElement, Render, Window};
use std::cell::RefCell;

#[gpui::test]
fn g12_vfix_pending_generations_keep_the_drawn_match_lines(cx: &mut TestAppContext) {
    let (handle, _read) = contents_needle(cx);
    snapshot(cx, handle, 6, 16, "src/main.rs", true);
    for (r#gen, listing, text) in [(7, 17, "x"), (8, 18, "y")] {
        key(cx, handle, text, Some(text));
        reply(cx, handle, 0, &matches(r#gen, listing, "pending.rs", true));
        frame(cx, handle);
        edit(cx, handle, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.listing, 16);
            let shown = shell
                .contents_blocks(0)
                .expect("drawn rows retain their lines");
            assert_eq!(shown.blocks[0].row.name, "main.rs");
            assert!(
                host.list.borrow().view.contents,
                "pending lines cannot shrink drawn blocks"
            );
            assert_eq!(host.list.borrow().file_metrics().row, BLOCK_H);
        });
    }
    snapshot(cx, handle, 8, 18, "replacement.rs", true);
    reply(cx, handle, 0, &matches(7, 17, "late.rs", false));
    edit(cx, handle, |shell, _, _| {
        let shown = shell.contents_blocks(0).unwrap();
        assert_eq!(
            (shown.listing, shown.blocks[0].row.name.as_str()),
            (18, "replacement.rs")
        );
        assert!(shell.panes[0]
            .as_ref()
            .unwrap()
            .search
            .owner
            .operable(18, 0));
    });
}

#[test]
fn g12_vfix_marked_blocks_paint_above_the_opaque_contents_ground() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, _read) = contents_needle(&mut cx);
    edit(&mut cx, handle, |shell, _, _| {
        shell.view = crate::window::startup::View::List;
    });
    snapshot_n(&mut cx, handle, 6, 16, &paths("src/main.rs", 4), true);
    results(&mut cx, handle);
    for text in ["v", "j", "v", "j", "v"] {
        key(&mut cx, handle, text, Some(text));
    }
    let (host, held, rows) = edit(&mut cx, handle, |shell, window, cx| {
        assert_eq!(shell.panes[0].as_ref().unwrap().selected, [0, 1, 2]);
        let rows = shell.list_states(0, window, cx);
        let held = std::rc::Rc::new(shell.contents_blocks(0).unwrap());
        (shell.panes[0].take().unwrap(), held, rows)
    });
    // Isolate the production overlay so the underlying List cannot satisfy this assertion.
    let overlay = cx.open_window(size(px(900.), px(4. * BLOCK_H)), |_, _| Overlay {
        host,
        held,
        rows,
    });
    // The last case is Highlight on hover unticked, the fresh install: the pointer's block keeps its ground.
    for (focused, hovered, wash) in [
        (true, None, true),
        (true, Some(3), true),
        (false, None, true),
        (false, Some(3), true),
        (true, Some(3), false),
    ] {
        overlay
            .update(&mut cx, |view, _, _| {
                view.rows.focused = focused;
                view.rows.hovered = hovered;
                view.rows.hover_wash = wash;
            })
            .unwrap();
        cx.update_window(overlay.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            let palette = crate::list::Palette::inherited(&window.text_style(), theme);
            let quads = window.painted_quads();
            let markers = quads.iter().filter(|quad| {
                quad.bounds.size.width.as_f32() == 4. * scale
                    && quad.bounds.size.height.as_f32() == 4. * scale
                    && quad.bounds.left().as_f32() == 8. * scale
            });
            assert_eq!(markers.count(), 0, "selection uses the block surface");
            let last_ground = |index: usize| {
                let x = 860. * scale;
                let y = (index as f32 * BLOCK_H + 40.) * scale;
                quads
                    .iter()
                    .rfind(|quad| {
                        quad.bounds.left().as_f32() <= x
                            && quad.bounds.right().as_f32() > x
                            && quad.bounds.top().as_f32() <= y
                            && quad.bounds.bottom().as_f32() > y
                    })
                    .and_then(|quad| quad.background.as_solid())
            };
            // Moving focus changes the cursor edge, never the three selected fills.
            for index in [0, 1, 2] {
                assert_eq!(
                    last_ground(index),
                    Some(palette.marked),
                    "marked block {index}, focused={focused}, hover={hovered:?}"
                );
            }
            assert_eq!(
                last_ground(3),
                Some(if hovered.is_some() && wash {
                    palette.foreground.opacity(crate::list::HOVER)
                } else {
                    palette.background
                }),
                "unmarked block keeps its ground or hover wash, wash={wash}"
            );
            let edges = quads
                .iter()
                .filter(|quad| {
                    quad.bounds.size.width.as_f32() == 2. * scale
                        && quad.bounds.size.height.as_f32() == BLOCK_H * scale
                })
                .count();
            assert_eq!(
                edges,
                usize::from(focused),
                "only the focused cursor draws an edge"
            );
        })
        .unwrap();
    }
}

struct Overlay {
    host: crate::window::pane::PaneHost,
    held: std::rc::Rc<crate::g2::file_search::contents::Held>,
    rows: crate::list::RowStates,
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::state::Shell;
        let scroll = self.host.input.drawn(self.host.pane.scroll_y);
        let blocks = Shell::contents_element(
            &mut self.host,
            &flea::jsondoc::Json::Null,
            Some(std::rc::Rc::clone(&self.held)),
            self.rows.clone(),
            scroll,
            window,
            cx,
        )
        .map(Shell::contents_overlay);
        div().size_full().children(blocks)
    }
}

thread_local! {
    static LAUNCHED: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
}

fn record(argv: &[String]) -> crate::g2::open_with_properties::lane::Exit {
    LAUNCHED.with(|seen| seen.borrow_mut().push(argv.to_vec()));
    (Some(0), String::new())
}

#[gpui::test]
fn g12_vfix_local_opener_refuses_inoperable_and_missing_contents_identity(cx: &mut TestAppContext) {
    let (handle, _read) = contents_needle(cx);
    snapshot(cx, handle, 6, 16, "raw\u{fffd}.txt", false);
    edit(cx, handle, |shell, _, _| shell.opener[0].launch = record);
    LAUNCHED.with(|seen| seen.borrow_mut().clear());
    key(cx, handle, "enter", None);
    let explicit_open = |cx: &mut TestAppContext| {
        edit(cx, handle, |shell, window, cx| {
            shell.dispatch(
                crate::window::dispatch::Order::Action(crate::window::input::ActionEvent::bare(
                    "open",
                    flea::keys::Context::Listing,
                )),
                window,
                cx,
            );
        });
        cx.run_until_parked();
    };
    explicit_open(cx);
    LAUNCHED.with(|seen| {
        assert!(
            seen.borrow().is_empty(),
            "lossy display alias must never launch"
        )
    });
    edit(cx, handle, |shell, _, _| {
        shell.panes[0]
            .as_mut()
            .unwrap()
            .search
            .owner
            .matches
            .clear();
    });
    explicit_open(cx);
    LAUNCHED.with(|seen| {
        assert!(
            seen.borrow().is_empty(),
            "a contents placeholder without identity must never launch"
        )
    });
    reply(cx, handle, 0, &matches(6, 16, "raw\u{fffd}.txt", true));
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.listing, 16);
        assert!(host.search.owner.operable(16, host.pane.cursor));
    });
    explicit_open(cx);
    LAUNCHED.with(|seen| {
        let seen = seen.borrow();
        assert_eq!(
            seen.len(),
            1,
            "operable rows still use the production opener"
        );
        assert_eq!(seen[0][1], "--open");
    });
}

// EY-333: a contents failure for the newest gen stops the strip scanning and says why; an older gen's is dropped.
#[gpui::test]
fn ey333_contents_failure_settles_the_newest_gen_and_says_why(cx: &mut TestAppContext) {
    let (handle, _read) = contents_needle(cx);
    let failed = |r#gen: u64, why: &str| {
        format!(
            r#"{{"t":"error","where":"searchcontents","path":"/files","msg":"Contents search failed: {why}.", "gen":{gen}}}"#
        )
    };
    let total = edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().pane.held.total
    });
    let before = super::super::tests::call(cx, handle, "lastMessage");
    reply(cx, handle, 0, &failed(5, "an older gen"));
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let session = &shell.panes[0].as_ref().unwrap().search.owner.session;
        assert!(session.running, "an older gen's failure is dropped");
    });
    assert_eq!(
        super::super::tests::call(cx, handle, "lastMessage"),
        before,
        "an older gen's failure says nothing"
    );
    reply(cx, handle, 0, &failed(6, "ripgrep is unavailable"));
    frame(cx, handle);
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let session = &host.search.owner.session;
        assert!(!session.running, "the strip stops scanning");
        assert_eq!((session.answered, session.total), (6, 0));
        assert_eq!(host.pane.state.kind, crate::pane::states::Kind::Ready);
        assert_eq!(host.pane.held.total, total, "the drawn rows stay");
    });
    assert_eq!(
        super::super::tests::call(cx, handle, "lastMessage"),
        flea::ipc::wire::Reply::value("Contents search failed: ripgrep is unavailable.")
    );
}

#[gpui::test]
fn user_keys_ctrl_slash_symbol_and_name_open_contents_search(cx: &mut TestAppContext) {
    for spelling in ["/", "Slash"] {
        let (handle, _requests) = open(cx);
        edit(cx, handle, |shell, window, cx| {
            crate::window::user_keys::test_fixture::seed(shell, cx);
            shell.user_keys.facts.keys = flea::keys::user::parse(&format!(
                "[[ctrl]]\nkey = \"{spelling}\"\naction = \"searchContents\"\n"
            ));
            shell.user_keys_changed(window, cx);
            assert_eq!(
                shell.user_keys.facts.current_verdicts("default").unwrap(),
                &[flea::keys::user::Verdict::Live]
            );
        });
        control_key(cx, handle, "/");
        edit(cx, handle, |shell, _, _| {
            let search = &shell.panes[0].as_ref().unwrap().search.owner;
            assert!(search.typing(), "{spelling}");
            assert_eq!(search.session.kind, Kind::Contents);
        });
    }
}

#[gpui::test]
fn toggling_contents_back_to_names_reopens_session_and_erases_cleanly(cx: &mut TestAppContext) {
    use crate::window::navigate::Step;
    use flea::{json::field_str, protocol::Reply};
    let (handle, mut read) = open(cx);
    let send_empty = |cx: &mut TestAppContext, generation: usize, listing: usize| {
        edit(cx, handle, |shell, window, cx| {
            for reply in [
                Reply::Listed {
                    path: "/empty".into(),
                    total: 0,
                },
                Reply::Rows {
                    start: 0,
                    rows: Vec::new(),
                    listing,
                },
            ] {
                let ev = BackendEvent::Session { generation, reply };
                shell.receive(0, ev, window, cx);
            }
        });
    };
    edit(cx, handle, |shell, window, cx| {
        assert_eq!(
            shell.step(0, Step::Open("/empty".into()), window, cx),
            Ok(true)
        );
    });
    send_empty(cx, 0, 5);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(crate::pane::swap::HOLD_MS));
    cx.run_until_parked();
    frame(cx, handle);
    while read().is_some() {}
    control_key(cx, handle, "g");
    key(cx, handle, "x", Some("x"));
    snapshot_n(cx, handle, 1, 10, &[], true);
    while read().is_some() {}
    control_key(cx, handle, "g");
    let toggled: Vec<String> = std::iter::from_fn(&mut read).collect();
    assert_eq!(toggled.len(), 2, "{toggled:?}");
    assert_eq!(field_str(&toggled[0], "c").as_deref(), Some("searchopen"));
    assert_eq!(field_str(&toggled[1], "c").as_deref(), Some("searchquery"));
    assert_eq!(field_str(&toggled[1], "query").as_deref(), Some("x"));
    key(cx, handle, "backspace", None);
    let erased: Vec<String> = std::iter::from_fn(&mut read).collect();
    assert_eq!(erased.len(), 1, "{erased:?}");
    assert_eq!(field_str(&erased[0], "query").as_deref(), Some(""));
    let cleared = edit(cx, handle, |shell, _, _| {
        shell.panes[0].as_ref().unwrap().search.owner.session.r#gen as usize
    });
    send_empty(cx, cleared, 1001);
    frame(cx, handle);
    let empty_hero = edit(cx, handle, |shell, _, cx| {
        shell.surfaces[0].layers(cx).0 || shell.slots.states[0].is_some()
    });
    assert!(
        empty_hero,
        "erasing after Ctrl+G->x->Ctrl+G shows EmptyHero"
    );
}
