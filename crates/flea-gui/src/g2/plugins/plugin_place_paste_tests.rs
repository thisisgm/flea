use super::{place_model::*, place_ops::Action, rail_place_fixture::*};
use crate::{state::Shell, window::navigate::Step};
use flea::jsondoc::Json;
use gpui::{Entity, TestAppContext, VisualTestContext};

const ROOT: &str = "plugin://example.virtual-place/";
const PHOTOS: &str = "plugin://example.virtual-place/Photos";

fn open(cx: &mut TestAppContext) -> (Fixture, Entity<Shell>, VisualTestContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
    navigate(&shell, Step::OpenPlace(ROOT.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    (fixture, shell, cx)
}

fn settle(fixture: &mut Fixture, cx: &mut VisualTestContext) {
    fixture.pump(cx);
    frame(cx);
    fixture.pump(cx);
    frame(cx);
}

fn verb(shell: &Entity<Shell>, action: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.clipboard_action(action, window, cx));
        })
    });
}

fn names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .pane
            .held
            .rows
            .iter()
            .map(|r| r.name.clone())
            .collect()
    })
}

fn paste(cx: &mut TestAppContext, cutting: bool, read_only: bool) {
    let (mut fixture, shell, mut cx) = open(cx);
    fixture.read_only = read_only;
    shell.update(&mut cx, |s, _| s.panes[0].as_mut().unwrap().pane.cursor = 0);
    verb(&shell, if cutting { "cut" } else { "copy" }, &mut cx);
    settle(&mut fixture, &mut cx);
    navigate(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    verb(&shell, "paste", &mut cx);
    settle(&mut fixture, &mut cx);
    let op = if cutting { "move" } else { "copy" };
    assert_eq!(
        fixture.count(op),
        1,
        "clipboard must reach {op}; commands: {:?}",
        fixture.pane_calls
    );
    let request = fixture.calls.iter().find(|r| text(r, "op") == op).unwrap();
    assert_eq!(text(request, "dest"), "/Photos");
    assert_eq!(request.get("sourceLocal"), Some(&Json::Bool(false)));
    assert_eq!(request.get("destinationLocal"), Some(&Json::Bool(false)));
    assert_eq!(request.get("overwrite"), Some(&Json::Bool(false)));
    if read_only {
        assert_eq!(names(&shell, &mut cx), ["lake.png"]);
        let (_, refused) = said(&shell, &mut cx);
        assert_eq!(refused.len(), 1, "one refusal, said once: {refused:?}");
        assert!(refused[0].contains("This operation is unavailable in a plugin place."));
        shell.read_with(&cx, |s, cx| {
            let operations = &s.operation_view(0).unwrap().read(cx).model;
            assert!(!operations.wire.transfer.running);
            assert_eq!(operations.collide.state(), "idle");
        });
        fixture.read_only = false;
        verb(&shell, "paste", &mut cx);
        settle(&mut fixture, &mut cx);
        assert_eq!(
            fixture.count(op),
            2,
            "a refusal must leave the next paste usable"
        );
        assert!(names(&shell, &mut cx).contains(&"notes.txt".into()));
    } else {
        assert!(names(&shell, &mut cx).contains(&"notes.txt".into()));
    }
    navigate(&shell, Step::OpenPlace(ROOT.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    assert_eq!(
        names(&shell, &mut cx).contains(&"notes.txt".into()),
        !cutting || read_only
    );
}

#[gpui::test]
fn plugin_place_paste_copy_reaches_writable_place(cx: &mut TestAppContext) {
    paste(cx, false, false);
}

#[gpui::test]
fn plugin_place_paste_cut_reaches_writable_place(cx: &mut TestAppContext) {
    paste(cx, true, false);
}

#[gpui::test]
fn plugin_place_paste_non_writable_keeps_refusal(cx: &mut TestAppContext) {
    paste(cx, false, true);
}

fn copy_to(cx: &mut TestAppContext, moving: bool) {
    let (mut fixture, shell, mut cx) = open(cx);
    let listing = shell.read_with(&cx, |s, _| s.panes[0].as_ref().unwrap().pane.held.listing);
    shell.update(&mut cx, |s, _| {
        s.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .operation(format!(
                r#"{{"c":"menuaction","op":"snapshot","id":71,"listing":{listing},"rows":[0]}}"#
            ))
            .unwrap()
    });
    settle(&mut fixture, &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.copy_to_operation(0, 71, moving, PHOTOS, window, cx);
            s.operation_view(0).unwrap().update(cx, |view, _| {
                view.model
                    .key(&crate::test_catalogs::english(), "enter", false);
            });
            s.flush_operations(0, cx);
        })
    });
    settle(&mut fixture, &mut cx);
    let op = if moving { "move" } else { "copy" };
    assert_eq!(
        fixture.count(op),
        1,
        "Copy To must reach {op} for a plugin URI"
    );
    navigate(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    assert!(names(&shell, &mut cx).contains(&"notes.txt".into()));
    navigate(&shell, Step::OpenPlace(ROOT.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    assert_eq!(
        names(&shell, &mut cx).contains(&"notes.txt".into()),
        !moving
    );
}

#[gpui::test]
fn plugin_place_paste_copy_to_plugin_destination(cx: &mut TestAppContext) {
    copy_to(cx, false);
}

#[gpui::test]
fn plugin_place_paste_move_to_plugin_destination(cx: &mut TestAppContext) {
    copy_to(cx, true);
}

#[test]
fn plugin_place_paste_copy_to_carries_validated_paths_across_owners() {
    use crate::g2::file_ops::model::Operations;
    use flea::jsondoc;
    let cat = crate::test_catalogs::english();
    for source in [
        "/sandbox/notes.txt",
        "plugin://example.virtual-place/notes.txt",
    ] {
        let mut ops = Operations::new("default");
        ops.copy_to(71, false, PHOTOS);
        ops.key(&cat, "enter", false);
        assert_eq!(ops.outbox.len(), 1, "plugin destination must validate");
        let reply = format!(
            r#"{{"t":"menuaction","op":"validate","id":71,"ok":true,"paths":["{source}"],"dest":"{PHOTOS}"}}"#
        );
        ops.line(&cat, &reply, 0);
        let question = jsondoc::parse(&ops.outbox[1]).unwrap();
        assert_eq!(
            question.get("paths").unwrap(),
            &Json::Arr(vec![string(source)])
        );
        assert!(
            question.get("menuId").is_none(),
            "the destination never owns the source menu"
        );
    }
}

#[test]
fn plugin_place_paste_wire_trace_resolves_rows_before_transfer() {
    use flea::ui_logic_file_clipboard::{self as clip, Clip, Out, PendingPaste, Stamp};
    let mut model = Model {
        path: ROOT.into(),
        ..Default::default()
    };
    model
        .accept(
            &flea::jsondoc::parse(
                r#"{"op":"list","entries":[{"name":"notes.txt","kind":"file"}]}"#,
            )
            .unwrap(),
            &flea::jsondoc::parse("{}").unwrap(),
        )
        .unwrap();
    let read = flea::jsondoc::parse(r#"{"c":"paths","rows":[0]}"#).unwrap();
    let paths = match model.command(&read) {
        Ok(Action::Replies(rows)) => rows[0]
            .get("paths")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().into())
            .collect(),
        Err(error) => {
            println!("TRACE paths refusal: {error}");
            Vec::new()
        }
        _ => panic!("paths is a read"),
    };
    let current = Clip {
        paths,
        ..Default::default()
    };
    let effects = clip::plan(
        &current,
        false,
        &crate::test_catalogs::english(),
        &PendingPaste::transfer(PHOTOS),
        clip::Showing {
            path: PHOTOS,
            listing: 1,
            list_in_flight: false,
            recent: false,
            stamp: Stamp {
                year: 2026,
                month: 11,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            },
        },
    );
    let wire = match &effects[0] {
        Out::Send(line) => line.clone(),
        Out::Ask(ask) => crate::g2::file_clipboard::join::request(ask)
            .unwrap()
            .0
            .json(),
        other => panic!("unexpected effect: {other:?}"),
    };
    println!("TRACE paste wire: {wire}");
    let command = flea::jsondoc::parse(&wire).unwrap();
    let result = model.command(&command);
    if let Err(error) = &result {
        println!("TRACE paste refusal: {error}");
    }
    assert!(
        matches!(result, Ok(Action::Runtime { .. })),
        "file paste must reach the place protocol"
    );
}

#[gpui::test]
fn fx_eject2_a_plugin_place_paste_holds_its_paths_only_until_the_place_answers(
    cx: &mut TestAppContext,
) {
    let (mut fixture, shell, mut cx) = open(cx);
    shell.update(&mut cx, |s, _| s.panes[0].as_mut().unwrap().pane.cursor = 0);
    verb(&shell, "copy", &mut cx);
    settle(&mut fixture, &mut cx);
    navigate(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    verb(&shell, "paste", &mut cx);
    settle(&mut fixture, &mut cx);
    assert_eq!(fixture.count("copy"), 1, "{:?}", fixture.pane_calls);
    let held = shell.read_with(&cx, |s, _| {
        let backend = s.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
        backend.transfers_on(PHOTOS)
    });
    assert!(
        !held,
        "the place answered its paste, so no eject waits for it"
    );
}

fn menu_with_builtins(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> u64 {
    shell.update_in(cx, |shell, window, cx| {
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |host, cx| {
            for (manifest, enabled) in flea::ui_logic_plugin_settings::builtin::manifests() {
                if host.plugins.iter().any(|p| p.manifest.id == manifest.id) {
                    continue;
                }
                host.plugins
                    .push(flea::ui_logic_plugin_settings::wire::Plugin {
                        manifest,
                        enabled,
                        source: flea::ui_logic_plugin_settings::wire::Source::Builtin,
                        failure: None,
                        identity: String::new(),
                        mark_path: String::new(),
                        settings: Vec::new(),
                        shelf: None,
                    });
            }
            cx.notify();
        });
        shell.prepare_plugin_menu(window, cx);
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, _, cx| {
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, window, cx| {
        shell.open_menu(0, Some(0), (10., 10.), window, cx)
    });
    shell.read_with(cx, |s, _| s.menu.captured.as_ref().expect("menu").id)
}

fn answer_formats(
    fixture: &Fixture,
    id: u64,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> bool {
    let asked = fixture
        .pane_calls
        .iter()
        .any(|c| text(c, "c") == "formats" && num(c, "id") == id);
    if asked {
        let line = format!(
            r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"localsend":{{"installed":true,"command":"/usr/bin/localsend-cli","reason":""}}}}}}"#
        );
        shell.update_in(cx, |shell, window, cx| {
            shell.receive(0, crate::backend::Event::Producer(line), window, cx)
        });
    }
    asked
}

#[gpui::test]
fn a_menu_in_a_plugin_place_leaves_localsend_usable(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = open(cx);
    fixture.include_builtins = true;
    let id = menu_with_builtins(&shell, &mut cx);
    settle(&mut fixture, &mut cx);
    let asked = answer_formats(&fixture, id, &shell, &mut cx);
    settle(&mut fixture, &mut cx);
    assert!(!asked, "a plugin place menu must not query send providers");
    let checking = shell.read_with(&cx, |s, _| s.menu.providers.sides[0].localsend_checking());
    assert!(
        !checking,
        "LocalSend must not get stuck checking on a place"
    );
    shell.update_in(&mut cx, |shell, window, cx| shell.retire_menu(window, cx));
    shell.read_with(&cx, |s, _| {
        let backend = s.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
        backend.list("/local".into(), None, 1).unwrap();
        assert!(!backend.plugin_active());
    });
    settle(&mut fixture, &mut cx);
    fixture.pane_calls.clear();
    let id = menu_with_builtins(&shell, &mut cx);
    settle(&mut fixture, &mut cx);
    assert!(
        answer_formats(&fixture, id, &shell, &mut cx),
        "a local menu asks"
    );
    settle(&mut fixture, &mut cx);
    let peers = fixture
        .pane_calls
        .iter()
        .filter(|c| text(c, "c") == "localsend" && text(c, "op") == "peers")
        .count();
    assert_eq!(peers, 1, "LocalSend asks again on a local folder");
    // Returning to a plugin place hides cached send targets and never stalls activation.
    shell.update_in(&mut cx, |shell, window, cx| shell.retire_menu(window, cx));
    navigate(&shell, Step::OpenPlace(PHOTOS.into()), &mut cx);
    settle(&mut fixture, &mut cx);
    let _ = menu_with_builtins(&shell, &mut cx);
    settle(&mut fixture, &mut cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let mut ctx = flea::ui_logic_context_menus::build::Context::default();
        shell.provider_context(0, PHOTOS, &mut ctx);
        assert!(!ctx.localsend_installed && !ctx.taildrop_installed && !ctx.dropbox_installed);
        shell.menu.pending = Some(("plugin-send:flea.tailscale".into(), "peer".into()));
        assert!(!shell.provider_before_activation(window, cx));
    });
}
