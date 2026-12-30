//! Remember password: offered to a named SMB login alone, off until ticked, and saved only once the server took it.
use super::{
    dialog::{self, Dialog, Focus},
    drawing::Rect,
    input_tests,
    mount::{Effect, Mounts, Phase, Request},
    relay,
    service::{Service, ServiceEvent},
    view::NetworkView,
};
use crate::g2::device_rail::{
    process::{Event, Handle, Job, KillProbe, Outcome, Runner},
    secret::Secret,
};
use flea::ui_logic_network_shares::form::Protocol;
use gpui::{point, px, size, AppContext, Modifiers, TestAppContext};
use std::{cell::RefCell, rc::Rc};

const PASSWORD: &[u8] = b"fixture-password";

fn signed_in(protocol: Protocol) -> Dialog {
    let mut dialog = Dialog::default();
    dialog.open();
    dialog.form.pick(protocol);
    dialog.form.host = "nas.local".into();
    dialog.form.path = "media".into();
    dialog.form.user = "gm".into();
    dialog.password = Secret::from_bytes(PASSWORD);
    dialog
}

pub(super) fn request(uri: &str, remember: bool) -> Request {
    Request {
        id: 1,
        uri: uri.into(),
        label: "Media".into(),
        origin: 4,
        mounted: false,
        authenticated: true,
        password: Secret::from_bytes(PASSWORD),
        remember,
    }
}

fn words(job: &Job) -> Vec<String> {
    job.command_line()
        .map(|part| part.to_string_lossy().into_owned())
        .collect()
}

/// The helper's arguments, then the store job once the helper ended with `code`.
fn connect(uri: &str, remember: bool, code: i32) -> (Vec<String>, Option<Job>) {
    let mut mounts = Mounts {
        auth_binary: "/fixture/auth".into(),
        ..Mounts::default()
    };
    let effects = mounts.open_share(request(uri, remember), 0);
    let [Effect::Run { job, .. }] = &effects[..] else {
        panic!("{effects:?}")
    };
    let line = words(job);
    let effects = mounts.exited(mounts.generation, Phase::Auth, &Outcome::code(code), 1);
    let store = effects.into_iter().find_map(|effect| match effect {
        Effect::Store { job, origin: 4 } => Some(job),
        _ => None,
    });
    (line, store)
}

#[test]
fn remember_is_off_and_offered_to_a_named_smb_login_alone() {
    for protocol in flea::ui_logic_network_shares::form::PROTOCOLS {
        let mut dialog = signed_in(protocol);
        let smb = protocol == Protocol::Smb;
        assert!(!dialog.remember, "{protocol:?} opens unticked");
        assert_eq!(dialog.ring().contains(&Focus::Remember), smb);
        dialog.remember = true;
        let effect = dialog.submit().pop().unwrap();
        assert!(matches!(effect, dialog::Effect::Mount { remember, .. } if remember == smb));
        assert_eq!(relay::submitted(effect).unwrap().remember, smb);
    }
    let mut guest = signed_in(Protocol::Smb);
    guest.remember = true;
    guest.form.user = " ".into();
    assert!(!guest.ring().contains(&Focus::Remember));
    assert!(matches!(
        guest.submit()[..],
        [dialog::Effect::Mount {
            remember: false,
            ..
        }]
    ));
}

#[test]
fn remember_unticks_for_the_next_card() {
    let mut dialog = signed_in(Protocol::Smb);
    assert!(matches!(
        dialog.submit()[..],
        [dialog::Effect::Mount {
            remember: false,
            ..
        }]
    ));
    dialog.remember = true;
    dialog.close();
    dialog.open();
    assert!(!dialog.remember);
}

#[test]
fn remember_reaches_the_helper_and_stores_the_accepted_password() {
    let uri = "smb://gm@nas.local/media";
    let (line, store) = connect(uri, true, 0);
    assert_eq!(line[3..], ["/fixture/auth", "--store-password", uri]);
    let store = store.expect("an accepted password is stored");
    assert_eq!(
        words(&store),
        [
            "timeout",
            "--",
            "60",
            "secret-tool",
            "store",
            "--label=gm@nas.local",
            "--",
            "xdg:schema",
            "org.gnome.keyring.NetworkPassword",
            "protocol",
            "smb",
            "server",
            "nas.local",
            "user",
            "gm",
        ]
    );
    assert_eq!(store.stdin.as_ref().unwrap().expose(), PASSWORD);
    for line in [line, words(&store), vec![format!("{store:?}")]] {
        assert!(!line.iter().any(|word| word.contains("fixture-password")));
    }
}

#[test]
fn remember_stores_a_domain_and_a_port_the_address_names() {
    let (_, store) = connect("smb://WORK;gm%20t@nas.local:1445/media", true, 0);
    let line = words(&store.unwrap());
    assert_eq!(
        line[11..],
        [
            "server",
            "nas.local",
            "user",
            "gm t",
            "domain",
            "WORK",
            "port",
            "1445"
        ]
    );
}

#[test]
fn remember_stores_an_ipv6_server_in_brackets_as_gvfs_names_it() {
    let (_, store) = connect("smb://gm@[fe80::1]/media", true, 0);
    let line = words(&store.unwrap());
    assert_eq!(line[11..], ["server", "[fe80::1]", "user", "gm"]);
}

// GLib converts `--label=` from the locale's charset, so plain C fails every name that is not ASCII.
#[test]
fn remember_stores_a_name_that_is_not_ascii() {
    let (_, store) = connect("smb://m%C3%BCller@nas.local/media", true, 0);
    let store = store.unwrap();
    let line = words(&store);
    assert_eq!(line[5], "--label=m\u{fc}ller@nas.local");
    assert_eq!(line[11..], ["server", "nas.local", "user", "m\u{fc}ller"]);
    assert_eq!(store.env, [("LC_ALL".into(), "C.UTF-8".into())]);
}

#[test]
fn nothing_is_stored_unless_it_was_asked_for_accepted_and_smb() {
    for (uri, remember, code) in [
        ("smb://gm@nas.local/media", false, 0),
        ("smb://gm@nas.local/media", true, 1),
        ("smb://gm@nas.local/media", true, 2),
        ("smb://gm@nas.local/media", true, 124),
        ("smb://nas.local/media", true, 0),
        ("sftp://gm@nas.local/media", true, 0),
        ("davs://gm@nas.local/media", true, 0),
        ("ftp://gm@nas.local/media", true, 0),
    ] {
        let (line, store) = connect(uri, remember, code);
        assert!(store.is_none(), "{uri} {remember} {code}");
        let asked = remember && uri.starts_with("smb:");
        assert_eq!(line.contains(&"--store-password".into()), asked, "{uri}");
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    pub(super) jobs: RefCell<Vec<Vec<String>>>,
    pub(super) answers: RefCell<Vec<async_channel::Sender<Event>>>,
    pub(super) probes: RefCell<Vec<KillProbe>>,
}

impl Runner for Recorder {
    fn start(&self, job: Job) -> Handle {
        let (handle, send, probe) = Handle::probed();
        self.jobs.borrow_mut().push(words(&job));
        self.answers.borrow_mut().push(send);
        self.probes.borrow_mut().push(probe);
        handle
    }
}

#[gpui::test]
fn storing_never_holds_the_open_and_says_when_it_failed(cx: &mut TestAppContext) {
    for code in [0, 1] {
        let recorder = Rc::new(Recorder::default());
        let service = cx.new(|_| {
            Service::new(
                recorder.clone(),
                "/fixture/runtime".into(),
                "/usr/bin/true".into(),
            )
        });
        let seen = Rc::new(RefCell::new(Vec::new()));
        let heard = seen.clone();
        cx.update(|cx| {
            cx.subscribe(&service, move |_, event: &ServiceEvent, _| {
                heard.borrow_mut().push(match &event.0 {
                    Effect::Open { .. } => "open",
                    Effect::NotRemembered { origin: 4 } => "not remembered",
                    _ => return,
                })
            })
            .detach()
        });
        let answer = |job: usize, code: i32, stdout: &str| {
            let out = Outcome {
                code,
                stdout: stdout.into(),
                stderr: String::new(),
            };
            let sent = recorder.answers.borrow()[job].try_send(Event::Exited(out));
            sent.unwrap();
        };
        let uri = "smb://gm@nas.local/media";
        service.update(cx, |v, cx| v.open_share(request(uri, true), 0, cx));
        answer(0, 0, "");
        cx.run_until_parked();
        assert_eq!(recorder.jobs.borrow()[1][1], "info");
        assert_eq!(recorder.jobs.borrow()[2][3], "secret-tool");
        answer(1, 0, "local path: /fixture/media\n");
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), ["open"], "a waiting keyring holds nothing");
        answer(2, code, "");
        cx.run_until_parked();
        let said = if code == 0 {
            vec!["open"]
        } else {
            vec!["open", "not remembered"]
        };
        assert_eq!(*seen.borrow(), said);
        service.update(cx, |v, cx| v.open_share(request(uri, true), 0, cx));
        answer(3, 0, "");
        cx.run_until_parked();
        drop(service.update(cx, |v, cx| v.shutdown(cx)));
        assert!(recorder.probes.borrow()[5].killed(), "closing ends a wait");
    }
}

#[gpui::test]
fn remember_joins_above_the_hint_and_moves_no_field(cx: &mut TestAppContext) {
    let (_root, catalog) = input_tests::catalog();
    let (card, mut cx) =
        cx.add_window_view(|_, cx| NetworkView::new(catalog, input_tests::palette(), cx));
    cx.simulate_resize(size(px(850.), px(770.)));
    cx.update(|window, cx| {
        window.activate_window();
        card.update(cx, |v, cx| {
            v.open(window, cx);
            v.model.form.host = "nas.local".into();
            v.model.focus = Focus::User;
            v.load_input();
            v.changed(cx);
        });
    });
    // Every field by place: the row must arrive, tick and leave without shifting one, and only what is under it steps down.
    let frame = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| window.draw(cx));
        card.read_with(cx, |v, _| {
            let d = v.drawn.borrow();
            let hits: Vec<_> = d
                .hits
                .iter()
                .filter(|(focus, _)| {
                    use Focus::{Cancel, Connect, Discover, Remember};
                    !matches!(focus, Remember | Discover | Cancel | Connect)
                })
                .copied()
                .collect();
            let line = |text: &str| d.text.iter().find(|t| t.source.starts_with(text)).unwrap();
            let below = [line(v.password_note()).rect, line("Mounts as").rect];
            (d.origin, hits, below, d.card.unwrap().h)
        })
    };
    let said = |cx: &mut gpui::VisualTestContext, text: &str| {
        card.read_with(cx, |v, _| {
            v.drawn.borrow().text.iter().any(|t| &*t.source == text)
        })
    };
    let rest = frame(&mut cx);
    assert!(said(&mut cx, "The password is not saved."));
    assert!(!said(&mut cx, "Remember password"));
    cx.simulate_input("gm");
    let shown = frame(&mut cx);
    assert_eq!((shown.0, &shown.1), (rest.0, &rest.1));
    let lower = |rect: Rect| Rect {
        y: rect.y + 30.,
        ..rect
    };
    assert_eq!(shown.2, rest.2.map(lower), "straight down");
    assert_eq!(shown.3, rest.3 + 30.);
    assert!(said(&mut cx, "Remember password") && said(&mut cx, "The password is not saved."));
    cx.simulate_keystrokes("tab tab tab");
    assert_eq!(
        card.read_with(&cx, |v, _| v.model.focus),
        Focus::Remember,
        "after the password and its eye"
    );
    for (key, ticked) in [("space", true), ("enter", false), ("space", true)] {
        cx.simulate_keystrokes(key);
        assert_eq!(
            card.read_with(&cx, |v, _| v.model.remember),
            ticked,
            "{key}"
        );
        assert_eq!(frame(&mut cx), shown);
        assert_eq!(said(&mut cx, "Saved in the system keyring."), ticked);
    }
    let row = card.read_with(&cx, |v, _| {
        let d = v.drawn.borrow();
        let row = d
            .hits
            .iter()
            .find(|(f, _)| *f == Focus::Remember)
            .unwrap()
            .1;
        let field = v.field_rect(Focus::Password, d.card.unwrap().w).unwrap();
        assert!(row.y >= field.y + field.h && row.y + row.h <= shown.2[0].y);
        assert!(row.h >= crate::controls::HIT_MIN);
        point(px(d.origin.0 + row.x + 20.), px(d.origin.1 + row.y + 12.))
    });
    cx.simulate_click(row, Modifiers::default());
    assert!(!card.read_with(&cx, |v, _| v.model.remember));
    cx.simulate_keystrokes("tab");
    assert_eq!(card.read_with(&cx, |v, _| v.model.focus), Focus::Discover);
    cx.simulate_keystrokes("escape");
    assert!(!card.read_with(&cx, |v, _| v.model.opened));
}
