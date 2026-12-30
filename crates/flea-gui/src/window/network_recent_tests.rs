//! A share or folder and an older Recent on one side: whichever was chosen later stands, however late the history comes.
use super::*;
use flea::ui_logic_rail_places::order::recent_entry;
use gpui::App;

/// Chooses each row in turn on the real rail producer, all before the next draw.
fn choose(shell: &Entity<Shell>, rows: Vec<rail::RailEntry>, cx: &mut App) {
    let places = shell.read(cx).rail.as_ref().unwrap().places.clone();
    places.update(cx, |places, cx| {
        let count = rows.len();
        let heading = Heading::None;
        places.replace_sections(vec![RailSection { heading, rows }], cx);
        for index in 0..count {
            places.activate(index, cx);
        }
    });
}

fn folder(path: &str) -> rail::RailEntry {
    rail::RailEntry {
        kind: rail::Kind::Home,
        path: path.into(),
        ..Default::default()
    }
}

/// The history service answers the newest read, as its background task does, while that task is still out.
fn publish(shell: &Entity<Shell>, cx: &mut App) {
    let producer = shell.read(cx).rail.as_ref().unwrap().places.clone();
    let service = producer.read(cx).places.clone();
    service.update(cx, |service, cx| {
        service.history_reads += 1;
        cx.notify();
    });
}

/// The pane's folder, whether Recent stands there, and how many listings it asked for.
fn shown(shell: &Shell) -> (String, bool, usize) {
    let host = shell.panes[0].as_ref().unwrap();
    let pane = &host.pane;
    (pane.place().into(), host.recent.on, pane.list_requests)
}

/// The history arrived but no frame has shown it when the newer share opens.
#[gpui::test]
fn network_seat_a_newer_share_outranks_a_history_waiting_to_be_drawn(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    cx.update(|_, cx| choose(&shell, vec![recent_entry()], cx));
    let asked = origin(&shell, &mut cx);
    cx.update(|window, cx| {
        publish(&shell, cx);
        shell.update(cx, |_, cx| {
            // Runs after the producer took the history and before the draw that would open it.
            cx.defer_in(window, move |shell, window, cx| {
                shell.network_service(&opened(asked), window, cx);
                assert_eq!(shown(shell).0, "/fixture/late", "the share opens");
            })
        });
    });
    for drawn in ["the draw", "the history's own read"] {
        let (place, recent, _) = shell.read_with(&cx, |shell, _| shown(shell));
        assert_eq!(
            (place.as_str(), recent),
            ("/fixture/late", false),
            "after {drawn}"
        );
        frame(&mut cx);
    }
}

/// A share already on screen lists nothing when it opens, yet it is still the newer choice.
#[gpui::test]
fn network_seat_a_newer_share_already_shown_ends_an_older_recent(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    go(&shell, "/fixture/late", &mut cx);
    settle(&shell, "/fixture/late", &mut cx);
    for arrived in [false, true] {
        cx.update(|_, cx| choose(&shell, vec![recent_entry()], cx));
        let asked = origin(&shell, &mut cx);
        let before = shell.read_with(&cx, |shell, _| shown(shell));
        cx.update(|window, cx| {
            if arrived {
                publish(&shell, cx);
            }
            shell.update(cx, |_, cx| {
                cx.defer_in(window, move |shell, window, cx| {
                    shell.network_service(&opened(asked), window, cx)
                })
            });
        });
        // An unanswered read finishes in this frame.
        frame(&mut cx);
        let after = shell.read_with(&cx, |shell, _| shown(shell));
        assert_eq!(after, before, "arrived={arrived}");
        assert!(!after.1, "Recent never opened");
    }
}

/// The same share pressed on its mounted row, drawn while the history is out or with the history queued behind it.
#[gpui::test]
fn network_seat_a_mounted_row_already_shown_ends_an_older_recent(cx: &mut TestAppContext) {
    for arrived in [false, true] {
        let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
        go(&shell, "/fixture/late", &mut cx);
        settle(&shell, "/fixture/late", &mut cx);
        let mut mounted = share();
        (mounted.path, mounted.mounted) = ("/fixture/late".into(), true);
        let row = rail::RailEntry {
            kind: rail::Kind::Share,
            group: Group::Network,
            uri: mounted.uri.clone(),
            ..folder("/fixture/late")
        };
        shell.update(&mut cx, |shell, cx| {
            shell.network_publish(Some(vec![mounted]), cx)
        });
        let before = shell.read_with(&cx, |shell, _| shown(shell));
        // The history read runs only once the executor does, after this draw.
        cx.update(|window, cx| {
            choose(&shell, vec![recent_entry(), row], cx);
            if !arrived {
                window.refresh();
                window.draw(cx);
                return;
            }
            publish(&shell, cx);
            // The producer takes the answer once this update ends, so the draw that routes both waits behind it.
            shell.update(cx, |_, cx| {
                cx.defer_in(window, |shell, window, cx| {
                    let places = shell.rail.as_ref().unwrap().places.read(cx);
                    assert!(places.recent_queued(), "the history waits behind the share");
                    window.refresh();
                })
            });
        });
        for drawn in ["the draw", "the history's own read"] {
            let after = shell.read_with(&cx, |shell, _| shown(shell));
            assert_eq!(after, before, "arrived={arrived}, after {drawn}");
            frame(&mut cx);
        }
    }
}

/// A folder chosen after Recent stands, whichever of the two the next draw meets first.
#[gpui::test]
fn network_seat_a_newer_folder_outranks_a_recent_chosen_before_the_same_draw(
    cx: &mut TestAppContext,
) {
    for path in ["/fixture/start", "/fixture/newer"] {
        for arrived in [false, true] {
            let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
            go(&shell, "/fixture/start", &mut cx);
            settle(&shell, "/fixture/start", &mut cx);
            cx.update(|_, cx| {
                choose(&shell, vec![recent_entry(), folder(path)], cx);
                if arrived {
                    publish(&shell, cx);
                }
            });
            frame(&mut cx);
            let (place, recent, _) = shell.read_with(&cx, |shell, _| shown(shell));
            assert_eq!((place.as_str(), recent), (path, false), "arrived={arrived}");
        }
    }
}

/// A re-read of the standing history that arrives behind a queued folder never brings Recent back over it.
#[gpui::test]
fn network_seat_a_folder_outranks_a_history_read_again_before_the_same_draw(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    recent(&shell, &mut cx);
    settle(&shell, "/", &mut cx);
    cx.update(|window, cx| {
        choose(&shell, vec![folder("/fixture/newer")], cx);
        shell.update(cx, |shell, cx| {
            shell.step(0, Step::Reread, window, cx).unwrap()
        });
        publish(&shell, cx);
    });
    frame(&mut cx);
    let (place, recent, _) = shell.read_with(&cx, |shell, _| shown(shell));
    assert_eq!((place.as_str(), recent), ("/fixture/newer", false));
}
