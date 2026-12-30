use super::*;
use crate::{
    backend::Event as BackendEvent,
    rail::Mode,
    state::Shell,
    window::dispatch::test_shell::{land, open_root},
};
use std::time::Duration;

fn saved_home(
    producer: &Entity<Producer>,
    cx: &App,
) -> (impl Fn(&mut Window, &mut App) + use<>, usize, String) {
    let view = producer.read(cx);
    let element = RailElement::new(
        view.model.clone(),
        view.laid.clone(),
        Typeface::omarchy_default(),
        producer.clone(),
    );
    let home = controls(&view.laid.borrow(), &view.model.borrow(), view)
        .into_iter()
        .find(|control| control.node.label() == Some("Home"))
        .unwrap();
    assert!(home.node.supports_action(Action::Click));
    let index = home.target.row_index();
    let destination = view.entry_at(index).unwrap().path.clone();
    assert_ne!(destination, "/files");
    let action = element.accessible_action();
    (
        move |window, cx| action(&home.target, window, cx),
        index,
        destination,
    )
}

#[gpui::test]
fn rail_accessibility_saved_click_leaves_trash_for_home(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![], 1);
    let (click, destination) = cx.update(|window, cx| {
        let producer = shell.read(cx).rail.as_ref().unwrap().places.clone();
        let (click, _, destination) = saved_home(&producer, cx);
        shell.update(cx, |shell, cx| {
            let pane = shell.trash.as_ref().unwrap().pane.clone();
            pane.update(cx, |pane, _| pane.monitor_start = None);
            assert!(shell.trash_action("openTrash", window, cx));
            for fields in [
                r#""op":"list","total":1,"start":0,"rows":[{"uri":"trash:///notes.txt","original":"/files/notes.txt","identity":"notes","size":13}]"#,
                r#""op":"summary","bytes":13,"partial":false"#,
            ] {
                let id = pane.read(cx).view().request_id;
                shell.receive(
                    0,
                    BackendEvent::TrashLine(format!(
                        r#"{{"t":"trashbrowse","id":{id},"ok":true,{fields}}}"#
                    )),
                    window,
                    cx,
                );
            }
        });
        (click, destination)
    });
    for _ in 0..3 {
        cx.advance_clock(Duration::from_millis(200));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        let state = shell.read(cx);
        assert!(state.trash_opened(cx));
        assert!(state.slots.covers[0].is_some());
        assert!(!state.input_blocked(cx));

        click(window, cx);
        shell.update(cx, |shell, cx| {
            shell.route_rail(window, cx);
            assert!(!shell.trash_opened(cx), "rail Home must close Trash");
            assert!(shell.slots.covers[0].is_none());
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), destination);
        });
    });
    land(&shell, &mut cx, &destination, vec![], 2);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn assert_saved_click_refused(
    cx: &mut TestAppContext,
    block: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>),
) {
    let (shell, mut cx) = open_root(cx, "default");
    land(&shell, &mut cx, "/files", vec![], 1);
    cx.update(|window, cx| {
        let producer = shell.read(cx).rail.as_ref().unwrap().places.clone();
        let (click, index, destination) = saved_home(&producer, cx);
        click(window, cx);
        producer.update(cx, |view, _| {
            let requests = view.drain_events();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].event, Event::Open(destination));
            view.model.borrow_mut().renaming = Some(index);
        });
        shell.update(cx, |shell, cx| block(shell, window, cx));

        // A screen reader can still send its saved action before the next frame.
        assert_eq!(producer.read(cx).rename_index(), Some(index));
        click(window, cx);
        let rename = producer.read(cx).rename_index();
        shell.update(cx, |shell, cx| {
            shell.route_rail(window, cx);
            let place = shell.panes[0].as_ref().unwrap().pane.place();
            assert_eq!((rename, place), (Some(index), "/files"));
        });
    });
}

#[gpui::test]
fn rail_accessibility_saved_click_cannot_open_behind_a_modal(cx: &mut TestAppContext) {
    assert_saved_click_refused(cx, |shell, window, cx| {
        shell.open_overlay_copy_to(false, "/files", window, cx);
        assert!(shell.modal_card_holds_keyboard(cx));
        assert!(shell.input_blocked(cx));
    });
}

#[gpui::test]
fn rail_accessibility_saved_click_cannot_open_on_a_stopped_pane(cx: &mut TestAppContext) {
    assert_saved_click_refused(cx, |shell, _, cx| {
        let pane = shell.panes[0].as_mut().unwrap();
        assert!(!pane.stopped);
        pane.stopped = true;
        assert!(!shell.input_blocked(cx));
        assert!(shell.rail.as_ref().unwrap().host.read(cx).rail.shown());
    });
}

#[gpui::test]
fn rail_accessibility_saved_click_cannot_open_when_the_rail_is_hidden(cx: &mut TestAppContext) {
    assert_saved_click_refused(cx, |shell, _, cx| {
        let host = &shell.rail.as_ref().unwrap().host;
        host.update(cx, |host, cx| host.set_mode(Mode::Hidden, cx));
        assert!(!host.read(cx).rail.shown());
        assert!(!shell.input_blocked(cx));
        assert!(!shell.panes[0].as_ref().unwrap().stopped);
    });
}

#[gpui::test]
fn rail_accessibility_saved_click_cannot_open_from_the_unfocused_side(cx: &mut TestAppContext) {
    assert_saved_click_refused(cx, |shell, _, cx| {
        assert_eq!(shell.focus_side, 0);
        shell.focus_side = 1;
        assert!(!shell.input_blocked(cx));
        assert!(!shell.panes[0].as_ref().unwrap().stopped);
        assert!(shell.rail.as_ref().unwrap().host.read(cx).rail.shown());
    });
}
