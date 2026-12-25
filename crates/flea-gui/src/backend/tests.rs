use super::*;

#[path = "lifetime_tests.rs"]
mod lifetime;

#[test]
fn u09_backend_pipe_preserves_peeked_replies_for_the_columns_owner() {
    let mut command = Command::new("/bin/bash");
    command.args(["-c", r#"IFS= read -r line
printf '%s\n' '{"t":"peeked","path":"/files/child","first":320,"n":1,"rows":[{"n":"seed.txt","d":false}]}'
while IFS= read -r line; do :; done
"#]);
    let backend = Backend::start_command(command, "/files".into(), None, 320).unwrap();
    let _completion = backend.test_completion().unwrap();
    let event = backend.replies.recv_blocking().unwrap();
    let Event::Peeked(document) = event else {
        panic!("the backend discarded a watched peek: {event:?}")
    };
    let peek = crate::columns::peeks::Peeked::from_json(&document)
        .unwrap()
        .unwrap();
    assert_eq!(
        (peek.path.as_str(), peek.rows[0].name.as_str()),
        ("/files/child", "seed.txt")
    );
    backend.close_stdin();
    backend.drained().recv_blocking().unwrap();
}

#[test]
fn backend_argv_and_environment_match_the_qml_child() {
    let command = command();
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["--backend"]);
    assert_eq!(command.get_envs().count(), 0);
    assert!(command.get_current_dir().is_none());
}

#[test]
fn u32_trash_transport_retains_opaque_identity_and_refuses_other_commands() {
    for line in [
        r#"{"t":"trashbrowse","id":9,"op":"prepare","ok":true,"token":42,"count":1}"#,
        r#"{"t":"trashthumbed","id":7,"file":"/private/cache/image.png"}"#,
    ] {
        match transport::parse(line).unwrap() {
            Event::TrashLine(actual) => assert_eq!(actual, line),
            event => panic!("lost Trash payload: {event:?}"),
        }
    }
    let (backend, _requests) = Backend::test_channel();
    assert!(backend
        .trash_line(r#"{"c":"trashbrowse","op":"prepare","identities":["opaque"]}"#.into())
        .is_ok());
    assert!(backend.trash_line(r#"{"c":"quit"}"#.into()).is_err());
    assert!(backend
        .trash_line("{\"c\":\"trashbrowse\"}\n{\"c\":\"quit\"}".into())
        .is_err());
}

#[test]
fn a_reload_listed_line_carries_its_changed_count_and_others_carry_none() {
    let reload = r#"{"t":"listed","path":"/files","n":4,"changed":2}"#;
    assert_eq!(
        transport::parse_line(reload).unwrap().reload_changed,
        Some(2)
    );
    let plain = r#"{"t":"listed","path":"/files","n":4}"#;
    assert_eq!(transport::parse_line(plain).unwrap().reload_changed, None);
    let watch = r#"{"t":"changed","path":"/files"}"#;
    assert_eq!(transport::parse_line(watch).unwrap().reload_changed, None);
}

#[test]
fn a_reload_listed_line_from_the_child_sends_its_count_before_the_reply() {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-c",
        r#"IFS= read -r line
printf '%s\n' '{"t":"listed","path":"/files","n":4,"changed":2}'
while IFS= read -r line; do :; done
"#,
    ]);
    let backend = Backend::start_command(command, "/files".into(), None, 320).unwrap();
    let _completion = backend.test_completion().unwrap();
    let first = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(first, Event::ReloadChanged(2)),
        "the count goes first: {first:?}"
    );
    let second = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(
            &second,
            Event::Reply(flea::protocol::Reply::Listed { path, total: 4 }) if path == "/files"
        ),
        "then the listed reply itself: {second:?}"
    );
    backend.close_stdin();
    backend.drained().recv_blocking().unwrap();
}

// EY-468: a child line that is not protocol does not fail the pane, and the next reply still lands.
#[test]
fn a_garbled_child_line_is_not_a_backend_failure_and_the_next_reply_lands() {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-c",
        r#"IFS= read -r line
printf '%s\n' 'harness: this line is not backend protocol' '{"t":"listed","path":"/files","n":4}'
while IFS= read -r line; do :; done
"#,
    ]);
    let backend = Backend::start_command(command, "/files".into(), None, 320).unwrap();
    let _completion = backend.test_completion().unwrap();
    let first = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(first, Event::Garbled(_)),
        "one bad line is not a dead backend: {first:?}"
    );
    let second = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(
            &second,
            Event::Reply(flea::protocol::Reply::Listed { path, total: 4 }) if path == "/files"
        ),
        "the reply after it still lands: {second:?}"
    );
    backend.close_stdin();
    backend.drained().recv_blocking().unwrap();
}

#[test]
fn ey468_a_non_utf8_child_line_is_garbled_and_the_next_reply_lands() {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-c",
        r#"IFS= read -r line
printf '\377\n%s\n' '{"t":"listed","path":"/files","n":4}'
while IFS= read -r line; do :; done
"#,
    ]);
    let backend = Backend::start_command(command, "/files".into(), None, 320).unwrap();
    let _completion = backend.test_completion().unwrap();
    let first = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(first, Event::Garbled(_)),
        "bad bytes are one garbled line: {first:?}"
    );
    let second = backend.replies.recv_blocking().unwrap();
    assert!(
        matches!(&second, Event::Reply(flea::protocol::Reply::Listed { path, total: 4 }) if path == "/files"),
        "the valid reply after bad bytes still lands: {second:?}"
    );
    backend.close_stdin();
    backend.drained().recv_blocking().unwrap();
}

// A backend that let go of its output but that the kernel still holds drains the pane at once.
#[test]
fn a_quit_drains_once_the_backend_lets_go_of_its_output_before_it_can_exit() {
    let mut command = Command::new("/bin/bash");
    command.args([
        "-c",
        r#"while IFS= read -r line; do case $line in *'"quit"'*) break ;; esac; done
exec 1>&- 0<&-
sleep 10
"#,
    ]);
    let backend = Backend::start_command(command, "/files".into(), None, 320).unwrap();
    let _completion = backend.test_completion().unwrap();
    let started = Instant::now();
    backend.quit();
    backend.drained().recv_blocking().unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the pane waited {:?} on a backend whose output had ended",
        started.elapsed()
    );
}

#[test]
fn single_pass_parse_line_extracts_gen_writable_and_changed_including_escaped_keys() {
    let plain =
        transport::parse_line(r#"{"t":"listed","path":"/files","n":3,"changed":2}"#).unwrap();
    assert_eq!(plain.listed_folder, Some(("/files".into(), true)));
    assert_eq!(plain.reload_changed, Some(2));
    assert!(matches!(
        plain.event,
        Event::Reply(flea::protocol::Reply::Listed { total: 3, .. })
    ));

    let ro_gen = transport::parse_line(
        r#"{"t":"listed","path":"/ro","n":1,"\u0077":false,"\u0067en":7,"changed":4}"#,
    )
    .unwrap();
    assert_eq!(ro_gen.listed_folder, Some(("/ro".into(), false)));
    assert_eq!(ro_gen.reload_changed, None);
    assert!(matches!(
        ro_gen.event,
        Event::Session {
            generation: 7,
            reply: flea::protocol::Reply::Listed { total: 1, .. }
        }
    ));

    let bad_gen = r#"{"t":"rows","start":0,"listing":1,"rows":[],"\u0067en":"bad"}"#;
    assert_eq!(
        transport::parse_line(bad_gen).err().as_deref(),
        Some("gen must be an unsigned integer")
    );
}

#[test]
fn parse_line_routes_other_replies_to_their_owners() {
    fn event(line: &str) -> Event {
        transport::parse_line(line).unwrap().event
    }

    for kind in [
        "plugins",
        "pluginop",
        "pluginruntime",
        "pluginprogress",
        "pluginevent",
    ] {
        let line = format!(r#"{{"t":"{kind}"}}"#);
        assert!(
            matches!(event(&line), Event::Plugins(payload) if payload == line),
            "{kind}"
        );
    }
    for kind in ["trashbrowse", "trashthumbed", "trashdeletestarted"] {
        let line = format!(r#"{{"t":"{kind}"}}"#);
        assert!(
            matches!(event(&line), Event::TrashLine(payload) if payload == line),
            "{kind}"
        );
    }
    assert!(matches!(
        event(r#"{"t":"fsinfo","path":"/files","fs":"btrfs","free":5}"#),
        Event::Filesystem(_)
    ));
    assert!(matches!(
        event(r#"{"t":"dirsized","row":1,"bytes":18,"partial":false}"#),
        Event::ListDetails(crate::list::sizes::Reply::Sized { .. })
    ));
    assert!(matches!(
        event(r#"{"t":"peeked","path":"/files"}"#),
        Event::Peeked(_)
    ));
    assert!(matches!(event(r#"{"t":"jumped","id":1}"#), Event::Path(_)));
    assert!(matches!(
        event(r#"{"t":"changed","path":"/files"}"#),
        Event::Changed { .. }
    ));
    assert!(matches!(
        event(r#"{"t":"paths","paths":["/files"]}"#),
        Event::Paths(_)
    ));
    assert!(matches!(
        event(r#"{"t":"located","directory":"/files"}"#),
        Event::Located(_)
    ));
    for line in [r#"{"t":"menuaction","id":1}"#, r#"{"t":"future-reply"}"#] {
        assert!(
            matches!(event(line), Event::Producer(payload) if payload == line),
            "{line}"
        );
    }
}

#[test]
fn atomicity_backend_drop_recovers_poisoned_closing_lock() {
    let (backend, _) = Backend::test_channel();
    let closing = backend.closing.clone();
    assert!(std::panic::catch_unwind(|| {
        let _guard = closing.lock().unwrap();
        panic!("poison the backend closing lock");
    })
    .is_err());
    drop(backend);
    assert!(matches!(
        *closing.lock().unwrap_err().into_inner(),
        Closing::Quit(_)
    ));
}

fn flooded_backend() -> Backend {
    use super::start::REPLY_CHANNEL_CAP;
    let mut command = Command::new("/bin/bash");
    command.args([
        "-c",
        r#"IFS= read -r first
for ((i=0; i<$1; i++)); do
    printf '%s\n' '{"t":"changed","path":"/files"}'
done
printf '%s\n' '{"t":"listed","path":"/blocked","n":0}'
while IFS= read -r line; do
    case $line in *'"quit"'*) break;; esac
done
"#,
        "fixture",
        &REPLY_CHANNEL_CAP.to_string(),
    ]);
    let backend = Backend::start_with(command, r#"{"c":"noop"}"#.into()).unwrap();
    assert_eq!(backend.replies.capacity(), Some(REPLY_CHANNEL_CAP));
    // The worker records the extra reply's folder immediately before trying to send it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !backend.listed_writable("/blocked") {
        assert!(
            Instant::now() < deadline,
            "producer never reached the extra reply"
        );
        std::thread::yield_now();
    }
    assert_eq!(backend.replies.len(), REPLY_CHANNEL_CAP);
    backend
}

#[test]
fn atomicity_bounded_reply_channel_delivers_a_flood_without_dropping_events() {
    use super::start::REPLY_CHANNEL_CAP;
    let backend = flooded_backend();
    let _completion = backend.test_completion().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let recv = || loop {
        match backend.replies.try_recv() {
            Ok(event) => break event,
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::yield_now();
            }
            result => panic!("reply missing: {result:?}"),
        }
    };
    for _ in 0..REPLY_CHANNEL_CAP {
        assert!(matches!(recv(), Event::Changed { .. }));
    }
    assert!(matches!(
        recv(),
        Event::Reply(flea::protocol::Reply::Listed { path, .. }) if path == "/blocked"
    ));
    backend.close_stdin();
    assert!(matches!(recv(), Event::Drained));
}

#[test]
fn atomicity_backend_drop_releases_a_full_reply_channel_with_a_live_receiver() {
    let backend = flooded_backend();
    let replies = backend.replies.clone();
    let worker = backend.worker.lock().unwrap().take().unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(backend);
        done.send(worker.join()).unwrap();
    });
    finished
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert!(replies.is_closed());
    assert_eq!(replies.len(), super::start::REPLY_CHANNEL_CAP);
}

#[test]
fn a_numbered_answer_keeps_the_request_it_names() {
    for line in [
        r#"{"t":"listed","path":"/","n":1,"pickerGen":3}"#,
        r#"{"t":"rows","start":0,"listing":2,"rows":[{"n":"a","d":false,"s":0,"m":0,"p":33188,"i":"file"}],"pickerGen":3}"#,
        r#"{"t":"error","where":"scan","path":"/","msg":"denied","pickerGen":3}"#,
    ] {
        let event = transport::parse(line).unwrap();
        assert!(
            matches!(event, Event::Numbered { request: 3, .. }),
            "{line}"
        );
    }
    let nested = r#"{"t":"rows","start":0,"listing":2,"rows":[{"n":"a","pickerGen":3,"d":false,"s":0,"m":0,"p":33188,"i":"file"}]}"#;
    assert!(matches!(transport::parse(nested), Ok(Event::Reply(_))));
}

// One line that carries all three: the request it answers, the folder it lists and the folders open in it.
#[test]
fn a_numbered_listing_keeps_its_folder_and_the_ones_open_in_it() {
    let line = r#"{"t":"listed","path":"/d","n":1,"folderDev":7,"folderIno":9,"open":[{"n":"A","w":true,"dev":7,"ino":12}],"pickerGen":3}"#;
    let Ok(Event::Numbered { request: 3, event }) = transport::parse(line) else {
        panic!("the request was lost")
    };
    let Event::FolderListed { reply, folder } = *event else {
        panic!("the folder was lost: {event:?}")
    };
    assert!(matches!(reply, Reply::Listed { total: 1, .. }));
    let unnumbered = line.replace(r#","pickerGen":3"#, "");
    let alone = flea::protocol::parse_reply_envelope(&unnumbered).unwrap();
    assert_eq!(folder, alone.folder);
    assert_ne!(folder, Default::default());
}
