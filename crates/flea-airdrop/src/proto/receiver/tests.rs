use super::*;
use std::collections::BTreeMap;

fn offered(paths: &[(&str, &str, bool)]) -> plist::Value {
    use plist::Value;
    Value::Dict(BTreeMap::from([(
        "Files".into(),
        Value::Array(
            paths
                .iter()
                .map(|(name, path, directory)| {
                    Value::Dict(BTreeMap::from([
                        ("FileName".into(), Value::String((*name).into())),
                        ("FileBomPath".into(), Value::String((*path).into())),
                        ("FileIsDirectory".into(), Value::Bool(*directory)),
                    ]))
                })
                .collect(),
        ),
    )]))
}

// spec: ASK-5
#[test]
fn wrapped_photos_reach_the_confirmation_prompt() {
    let mut connection = Connection::new(Arc::new(Config::new("Receiver")));
    connection.ask(&offered(&[
        (
            "one.jpg",
            "./PHMediaFormatConversionRequest-one/one.jpg",
            false,
        ),
        (
            "two.jpg",
            "./PHMediaFormatConversionRequest-two/two.jpg",
            false,
        ),
    ]));
    let Some(Event::Ask(request)) = connection.poll() else {
        panic!("missing prompt")
    };
    assert!(matches!(request.offer, Offer::Files(files) if files.len() == 2));
}

/// The response to the prompt, once it's answered or timed out.
fn prompt_answer(connection: &mut Connection) -> Vec<u8> {
    let mut answer = None;
    while let Some(event) = connection.poll() {
        if let Event::Transmit(bytes) = event {
            answer = Some(bytes);
        }
    }
    answer.expect("no response")
}

fn prompting() -> Connection {
    let mut connection = Connection::new(Arc::new(Config::new("Receiver")));
    connection.ask(&offered(&[("photo.jpg", "./photo.jpg", false)]));
    assert!(matches!(connection.poll(), Some(Event::Ask(_))));
    connection
}

// spec: ASK-2
#[test]
fn a_decline_is_answered_with_401() {
    let mut connection = prompting();
    connection.decline();
    assert!(prompt_answer(&mut connection).starts_with(b"HTTP/1.1 401 Unauthorized\r\n"));
    assert!(matches!(connection.state, State::Closed));
}

// spec: ASK-2
#[test]
fn a_prompt_that_times_out_is_answered_with_401() {
    let mut connection = prompting();
    connection.timeout();
    assert!(prompt_answer(&mut connection).starts_with(b"HTTP/1.1 401 Unauthorized\r\n"));
    assert!(matches!(connection.state, State::Closed));
}

// spec: ASK-5, SEC-1
#[test]
fn wrapped_paths_still_require_safe_paths_and_the_displayed_file_name() {
    for (path, directory) in [
        ("../photo.jpg", false),
        ("/folder/photo.jpg", false),
        ("./folder/../photo.jpg", false),
        ("./folder/deeper/photo.jpg", false),
        ("./folder/other.jpg", false),
        ("./folder/photo.jpg", true),
    ] {
        let mut connection = Connection::new(Arc::new(Config::new("Receiver")));
        connection.ask(&offered(&[("photo.jpg", path, directory)]));
        assert!(
            !connection
                .events
                .iter()
                .any(|event| matches!(event, Event::Ask(_))),
            "accepted {path}"
        );
    }
}
