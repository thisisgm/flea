use super::*;
use crate::i18n::Paths;
use std::path::PathBuf;

fn english() -> I18n {
    let none = PathBuf::from("/nonexistent/flea-airdrop-ask");
    I18n::load(Paths {
        omarchy: none.clone(),
        language_file: none,
        catalogs: Vec::new(),
    })
}

#[test]
fn approvals_correlate_each_answer_with_its_request_id() {
    let stream = concat!(
        r#"{"event":"request","id":31,"sender":"Jane's iPhone","items":["a.png"]}"#,
        "\n",
        r#"{"event":"request","id":42,"sender":"Mac","items":["b.txt","c.txt"]}"#,
        "\n",
        r#"{"event":"request","id":-1,"items":["ignored"]}"#,
        "\n",
        r#"{"event":"withdrawn","id":42}"#,
        "\n",
    );
    let mut requests = Vec::new();
    let mut replies = Vec::new();
    let mut events = Vec::new();
    serve(
        stream.as_bytes(),
        &mut replies,
        |request| {
            requests.push(request.clone());
            requests.len() == 1
        },
        |line| events.extend(heard(&line)),
    );
    assert_eq!(
        requests[0],
        Request {
            sender: "Jane's iPhone".into(),
            files: vec!["a.png".into()]
        }
    );
    assert_eq!(requests[1].files, ["b.txt", "c.txt"]);
    assert_eq!(events, [Heard::Withdrawn]);
    assert_eq!(
        String::from_utf8(replies).unwrap(),
        "{\"id\":31,\"accept\":true}\n{\"id\":42,\"accept\":false}\n"
    );
}

#[test]
fn receive_events_keep_paths_urls_failures_and_withdrawals_distinct() {
    let i18n = english();
    assert_eq!(
        heard(r#"{"event":"received","id":9,"paths":["/d/a.png","/d/b.png"]}"#),
        [Heard::File("a.png".into()), Heard::File("b.png".into())]
    );
    assert_eq!(
        heard(r#"{"event":"urls","id":10,"urls":["https://example.com/"]}"#),
        [Heard::Link("https://example.com/".into())]
    );
    assert_eq!(
        heard(r#"{"event":"failed","id":11,"reason":"reset"}"#),
        [Heard::Failed("reset".into())]
    );
    assert!(heard(r#"{"event":"progress","id":9,"file":"/d/a.png"}"#).is_empty());
    let said = |h: &Heard, n| heard_said(&i18n, h, n);
    assert_eq!(
        said(&Heard::File("a.txt".into()), 1),
        ("Received a.txt with AirDrop".to_string(), false)
    );
    assert_eq!(
        said(&Heard::File("b.txt".into()), 3),
        ("Received 3 items with AirDrop".to_string(), false)
    );
    assert_eq!(
        said(&Heard::Link("https://example.com/".into()), 1),
        (
            "Received https://example.com/ with AirDrop".to_string(),
            false
        )
    );
    assert_eq!(
        said(&Heard::Failed("reset".into()), 1),
        ("AirDrop · reset".to_string(), true)
    );
    assert_eq!(
        said(&Heard::Withdrawn, 1),
        ("AirDrop could not finish the transfer.".to_string(), true)
    );
}

#[test]
fn the_notification_names_the_sender_and_files_escaped_and_carries_accept_and_decline() {
    let i18n = english();
    let one = Request {
        sender: "Tom & Jerry's <iPhone>".into(),
        files: vec!["a&b.png".into()],
    };
    assert_eq!(
        ask_body(&i18n, &one),
        "Tom &amp; Jerry's &lt;iPhone&gt; wants to send a&amp;b.png"
    );
    let unnamed = Request {
        sender: String::new(),
        files: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        ask_body(&i18n, &unnamed),
        "A nearby device wants to send 2 items"
    );
    let argv = ask_argv("body", "Accept", "Decline");
    assert_eq!(
        argv,
        [
            "timeout",
            "12",
            "notify-send",
            "--app-name=Flea",
            "--print-id",
            "--expire-time=12000",
            "--action=accept=Accept",
            "--action=decline=Decline",
            "--",
            "AirDrop",
            "body"
        ]
    );
}

#[test]
fn an_answered_or_expired_ask_is_closed_by_its_own_id_and_only_accept_accepts() {
    assert_eq!(asked("42\naccept\n"), (Some(42), true));
    assert_eq!(asked("42\ndecline\n"), (Some(42), false));
    assert_eq!(asked("42\n"), (Some(42), false));
    assert_eq!(asked("accept\n"), (None, false));
    assert_eq!(asked(""), (None, false));
    assert_eq!(
        close_argv(42),
        [
            "gdbus",
            "call",
            "--session",
            "--timeout=1",
            "--dest=org.freedesktop.Notifications",
            "--object-path=/org/freedesktop/Notifications",
            "--method=org.freedesktop.Notifications.CloseNotification",
            "42"
        ]
    );
}

// The receiver stops waiting 15 s after its prompt, so the ask and its close must end first; checked when the tests build.
const _: () = assert!(ASK_SECS + CLOSE_SECS < 15);
