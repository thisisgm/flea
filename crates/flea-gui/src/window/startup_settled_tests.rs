//! Independent last-to-complete checks for every clause of Shell::startup_settled.
use crate::{
    backend::{status::Filesystem, Backend, Event as BackendEvent},
    g2::trash_browser::monitor::{Heard, Monitor},
    state::{constructor_fixture::Services, Shell},
    window::{
        dispatch::test_shell::{land, row},
        locale::Snapshot,
        root::Root,
        startup::{Arguments, Launch, Settings},
    },
};
use gpui::{px, size, AppContext, Entity, TestAppContext, VisualTestContext};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

thread_local! {
    static TRASH_TX: RefCell<Option<async_channel::Sender<Heard>>> = const { RefCell::new(None) };
}

const FORMATS_LINE: &str = r#"{"t":"formats","archive":["zip","tar"],"extract":{"archive":true,"sevenZip":true,"zip":true}}"#;
const HEADLESS_CLIP_ERROR: &str = r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":"","skipped":0,"error":"no wayland display"}"#;
const PLUGIN_LIST_REPLY: &str = r#"{"t":"plugins","id":1,"plugins":[]}"#;

fn controlled_trash_monitor() -> crate::g2::trash_browser::monitor::Started {
    let (monitor, tx, rx) = Monitor::test_channel();
    TRASH_TX.with(|slot| *slot.borrow_mut() = Some(tx));
    Ok((monitor, rx))
}

fn open_controlled(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    VisualTestContext,
    async_channel::Sender<BackendEvent>,
    async_channel::Sender<Heard>,
) {
    let document = flea::jsondoc::parse(
        r#"{"keys":"default","view":"list","places":{"rail":"hidden","showHome":true,"showTrash":true}}"#,
    )
    .unwrap();
    let document = crate::state::tests::without_custom_actions(document);
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let launch = Launch::resolve(
        Settings::from_json(document),
        Arguments {
            path: Some("/files".into()),
            select: None,
        },
        &home,
    );
    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (_sender, events) = async_channel::unbounded();
    cx.update(|cx| {
        cx.set_global(Services {
            backend: |_, cx| {
                let (backend, requests) = Backend::test_channel();
                cx.on_release(move |_, _| drop(requests)).detach();
                Ok(backend)
            },
            monitor: Some(controlled_trash_monitor),
        });
    });
    let (root, mut cx) = cx.add_window_view(|window, cx| Root {
        shell: cx.new(|cx| Shell::new(launch, locale, events, window, cx)),
    });
    let shell = root.read_with(&cx, |root, _| root.shell.clone());
    cx.simulate_resize(size(px(1080.), px(700.)));
    cx.run_until_parked_with_frame();
    land(&shell, &mut cx, "/files", vec![row("audit.txt", false)], 1);
    let backend_tx = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .as_ref()
            .unwrap()
            .test_output()
    });
    let trash_tx = TRASH_TX.with(|slot| slot.borrow_mut().take().expect("trash monitor tx"));
    (shell, cx, backend_tx, trash_tx)
}

fn send_fs(backend_tx: &async_channel::Sender<BackendEvent>) {
    backend_tx
        .try_send(BackendEvent::FilesystemDetails {
            facts: Filesystem {
                path: "/files".into(),
                name: "ext4".into(),
                free: Some(1_000),
                class: String::new(),
                tagable: Some(true),
            },
            class: String::new(),
        })
        .unwrap();
}

fn send_formats(backend_tx: &async_channel::Sender<BackendEvent>) {
    backend_tx
        .try_send(BackendEvent::Producer(FORMATS_LINE.into()))
        .unwrap();
}

fn send_headless_clip_error(backend_tx: &async_channel::Sender<BackendEvent>) {
    backend_tx
        .try_send(BackendEvent::Producer(HEADLESS_CLIP_ERROR.into()))
        .unwrap();
}

fn watch_shell(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Rc<Cell<usize>>, gpui::Subscription, u64) {
    let notifies = Rc::new(Cell::new(0usize));
    let seen = Rc::clone(&notifies);
    let sub = cx.update(|_, app| app.observe(shell, move |_, _| seen.set(seen.get() + 1)));
    let before = cx.update(|window, _| window.rendered_frame_id());
    (notifies, sub, before)
}

fn settled(shell: &Entity<Shell>, cx: &VisualTestContext, has_display: bool) -> bool {
    shell.read_with(cx, |shell, cx| {
        shell.startup_settled_for(0, has_display, cx)
    })
}

#[gpui::test]
fn startup_settled_holds_for_formats_as_last_outstanding_condition(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_fs(&backend_tx);
    send_headless_clip_error(&backend_tx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    cx.run_until_parked_with_frame();

    assert!(!settled(&shell, &cx, false), "formats last (headless)");
    assert!(!settled(&shell, &cx, true), "formats last (display)");

    let (notifies, _sub, before) = watch_shell(&shell, &mut cx);
    send_formats(&backend_tx);
    cx.run_until_parked_with_frame();

    assert!(settled(&shell, &cx, false), "settled after formats lands");
    assert_eq!(
        notifies.get(),
        0,
        "menu-closed formats must not notify Shell"
    );
    assert_eq!(
        cx.update(|window, _| window.rendered_frame_id()),
        before,
        "menu-closed formats must not advance rendered_frame_id"
    );
}

#[gpui::test]
fn startup_settled_holds_for_trash_count_as_last_outstanding_condition(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_fs(&backend_tx);
    send_headless_clip_error(&backend_tx);
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    send_formats(&backend_tx);
    cx.run_until_parked_with_frame();

    assert!(!settled(&shell, &cx, false), "Trash last (headless)");
    assert!(!settled(&shell, &cx, true), "Trash last (display)");

    let (notifies, _sub, before) = watch_shell(&shell, &mut cx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    cx.run_until_parked_with_frame();

    assert!(settled(&shell, &cx, false), "settled after Trash Count(0)");
    assert_eq!(notifies.get(), 0, "initial Count(0) must not notify Shell");
    assert_eq!(
        cx.update(|window, _| window.rendered_frame_id()),
        before,
        "initial Count(0) must not advance rendered_frame_id"
    );
}

#[gpui::test]
fn startup_settled_holds_for_filesystem_as_last_outstanding_condition(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_headless_clip_error(&backend_tx);
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    send_formats(&backend_tx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    cx.run_until_parked_with_frame();

    assert!(!settled(&shell, &cx, false), "filesystem last (headless)");
    assert!(!settled(&shell, &cx, true), "filesystem last (display)");

    send_fs(&backend_tx);
    cx.run_until_parked_with_frame();
    assert!(
        settled(&shell, &cx, false),
        "settled after filesystem lands"
    );
}

#[gpui::test]
fn startup_settled_holds_for_configured_plugin_initial_list_reply(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_fs(&backend_tx);
    send_headless_clip_error(&backend_tx);
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    send_formats(&backend_tx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.follow_plugins(window, cx)
    });
    let host = shell.read_with(&cx, |shell, _| shell.plugins.host.clone().unwrap());
    let plugin_tx = host.update(&mut cx, |host, cx| host.test_start_configured(cx));
    cx.run_until_parked_with_frame();

    assert!(
        host.read_with(&cx, |host, _| host.pending_count() == 0),
        "initial list is tracked separately from runtime pending map"
    );
    assert!(
        !settled(&shell, &cx, false),
        "plugin initial list last (headless)"
    );
    assert!(
        !settled(&shell, &cx, true),
        "plugin initial list last (display)"
    );

    plugin_tx
        .try_send(BackendEvent::Plugins(PLUGIN_LIST_REPLY.into()))
        .unwrap();
    cx.run_until_parked_with_frame();
    assert!(
        settled(&shell, &cx, false),
        "settled after initial list reply"
    );
}

#[gpui::test]
fn startup_settled_clears_configured_plugin_initial_list_on_host_close(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_fs(&backend_tx);
    send_headless_clip_error(&backend_tx);
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    send_formats(&backend_tx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.follow_plugins(window, cx)
    });
    let host = shell.read_with(&cx, |shell, _| shell.plugins.host.clone().unwrap());
    let plugin_tx = host.update(&mut cx, |host, cx| host.test_start_configured(cx));
    cx.run_until_parked_with_frame();
    assert!(
        !settled(&shell, &cx, false),
        "holding before plugin host close"
    );

    plugin_tx.try_send(BackendEvent::Drained).unwrap();
    cx.run_until_parked_with_frame();
    assert!(
        settled(&shell, &cx, false),
        "settled after plugin host close"
    );
}

#[gpui::test]
fn startup_settled_waits_for_clip_watch_only_when_headless(cx: &mut TestAppContext) {
    let (shell, mut cx, backend_tx, trash_tx) = open_controlled(cx);
    send_fs(&backend_tx);
    shell.update(&mut cx, |shell, cx| shell.archive_ask_formats(0, cx));
    send_formats(&backend_tx);
    trash_tx.try_send(Heard::Count(0)).unwrap();
    cx.run_until_parked_with_frame();

    assert!(
        settled(&shell, &cx, true),
        "real display mode must never block on clipWatch"
    );
    assert!(
        !settled(&shell, &cx, false),
        "headless mode must wait for terminal clipWatch reply"
    );

    let (notifies, _sub, before) = watch_shell(&shell, &mut cx);
    send_headless_clip_error(&backend_tx);
    cx.run_until_parked_with_frame();

    assert!(
        settled(&shell, &cx, false),
        "headless mode settles after clipWatch error"
    );
    assert_eq!(
        notifies.get(),
        0,
        "headless clipWatch error must not notify Shell"
    );
    assert_eq!(
        cx.update(|window, _| window.rendered_frame_id()),
        before,
        "headless clipWatch error must not advance rendered_frame_id"
    );
}
