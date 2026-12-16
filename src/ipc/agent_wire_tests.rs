use super::*;
use std::io::Cursor;

#[test]
fn request_ids_and_params_keep_their_json_types() {
    for (source, id) in [
        (r#""a\n\u00e9""#, Id::String("a\n\u{e9}".into())),
        ("1.20e+3", Id::Number("1.20e+3".into())),
        ("null", Id::Null),
    ] {
        let line =
            format!(r#"{{"jsonrpc":"2.0","method":"agent.ping","id":{source},"params":[1]}}"#);
        let request = Request::decode(&line).unwrap();
        assert_eq!(request.id, Some(id.clone()));
        assert_eq!(request.method, "agent.ping");
        assert_eq!(request.params, Some(Json::Arr(vec![Json::Num("1".into())])));
        let response = Response {
            id,
            outcome: Ok(Json::Bool(true)),
        }
        .encode();
        let expected = format!(r#"{{"jsonrpc":"2.0","id":{source},"result":true}}"#)
            .replace(r"\u00e9", "\u{e9}");
        assert_eq!(response, expected + "\n");
    }
    let notification = Request::decode(r#"{"jsonrpc":"2.0","method":"agent.ping"}"#).unwrap();
    assert_eq!(notification.id, None);
    assert_eq!(notification.params, None);
}

#[test]
fn rejects_bad_envelopes_and_preserves_id_for_invalid_params() {
    for (line, code) in [
        ("{", PARSE_ERROR),
        ("{\"jsonrpc\":\"2.0\"} trailing", PARSE_ERROR),
        (
            "{\"jsonrpc\":\"2.0\",\"method\":\"raw\tcontrol\"}",
            PARSE_ERROR,
        ),
        (
            r#"{"jsonrpc":"1.0","method":"agent.ping"}"#,
            INVALID_REQUEST,
        ),
        (r#"{"method":"agent.ping"}"#, INVALID_REQUEST),
        (r#"{"jsonrpc":"2.0"}"#, INVALID_REQUEST),
        (r#"{"jsonrpc":"2.0","method":null}"#, INVALID_REQUEST),
        (
            r#"{"jsonrpc":"2.0","method":"agent.ping","id":false}"#,
            INVALID_REQUEST,
        ),
        (
            r#"{"jsonrpc":"2.0","method":"agent.ping","id":[]}"#,
            INVALID_REQUEST,
        ),
        ("[]", INVALID_REQUEST),
        ("null", INVALID_REQUEST),
        (
            r#"{"jsonrpc":"2.0","method":"agent.ping","id":3,"params":null}"#,
            INVALID_PARAMS,
        ),
    ] {
        let fault = Request::decode(line).unwrap_err();
        assert_eq!(fault.error.code, code, "{line}");
        let id = if code == INVALID_PARAMS {
            Id::Number("3".into())
        } else {
            Id::Null
        };
        assert_eq!(fault.id, Some(id));
    }
    let fault =
        Request::decode(r#"{"jsonrpc":"2.0","method":"agent.ping","params":true}"#).unwrap_err();
    assert_eq!(fault.id, None);
    assert!(!fault.closes_connection());
}

#[test]
fn bounded_requests_count_the_terminator_and_keep_the_following_frame() {
    let request = br#"{"jsonrpc":"2.0","method":"agent.ping","params":{}}"#;
    let mut exact = request.to_vec();
    exact.resize(MAX_AGENT_REQ_BYTES - 1, b' ');
    exact.push(b'\n');
    let mut two = exact.clone();
    two.extend_from_slice(request);
    two.push(b'\n');
    let mut cursor = Cursor::new(two);
    assert_eq!(
        read_request(&mut cursor).unwrap(),
        read_request(&mut cursor).unwrap()
    );
    assert!(matches!(read_request(&mut cursor), Err(ReadError::Closed)));

    exact.insert(exact.len() - 1, b' ');
    let mut cursor = Cursor::new(exact);
    let Err(ReadError::Protocol(fault)) = read_request(&mut cursor) else {
        panic!("oversized request accepted");
    };
    assert_eq!(fault.error.code, INVALID_REQUEST);
    assert_eq!(cursor.position() as usize, MAX_AGENT_REQ_BYTES);
}

#[test]
fn bounded_replies_and_structured_errors() {
    let response = Response {
        id: Id::String("original".into()),
        outcome: Err(Error {
            code: STALE_REVISION,
            message: "Stale revision".into(),
            data: Some(Json::Num("34".into())),
        }),
    };
    let encoded = response.encode();
    let decoded = read_reply(&mut Cursor::new(encoded)).unwrap();
    assert_eq!(decoded.get("id").and_then(Json::as_str), Some("original"));
    assert_eq!(
        decoded.get("error").unwrap().get("data"),
        Some(&Json::Num("34".into()))
    );
    assert!(decoded.get("result").is_none());

    let oversize = Response {
        id: Id::Number("9".into()),
        outcome: Ok(Json::Str("x".repeat(MAX_AGENT_REPLY_BYTES))),
    }
    .encode();
    let decoded = read_reply(&mut Cursor::new(oversize)).unwrap();
    assert_eq!(decoded.get("id"), Some(&Json::Num("9".into())));
    assert_eq!(
        decoded.get("error").unwrap().get("code"),
        Some(&Json::Num(INTERNAL_ERROR.to_string()))
    );

    let mut cursor = Cursor::new(vec![b' '; MAX_AGENT_REPLY_BYTES + 1]);
    let Err(ReadError::Protocol(fault)) = read_reply(&mut cursor) else {
        panic!("oversized reply accepted");
    };
    assert_eq!(fault.error.code, INVALID_REQUEST);
    assert_eq!(cursor.position() as usize, MAX_AGENT_REPLY_BYTES);
}

#[test]
fn truncated_invalid_utf8_deep_and_mutated_frames_are_safe() {
    for bytes in [b"{".as_slice(), b"\xff\n", b"\n"] {
        let Err(ReadError::Protocol(fault)) = read_request(&mut Cursor::new(bytes)) else {
            panic!("malformed frame accepted");
        };
        assert_eq!(fault.error.code, PARSE_ERROR);
    }
    let deep = format!("{}0{}", "[".repeat(10_000), "]".repeat(10_000));
    assert_eq!(Request::decode(&deep).unwrap_err().error.code, PARSE_ERROR);

    let seed = b"{\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\",\"params\":{\"a\":\"\\u00e9\"},\"id\":7}\n";
    for index in 0..seed.len() - 1 {
        for byte in [0, b'\t', b'"', b'\\', 0x80, 0xff] {
            let mut mutated = seed.to_vec();
            mutated[index] = byte;
            let _ = read_request(&mut Cursor::new(&mutated));
            let _ = wire::read_incoming(&mut Cursor::new(&mutated));
        }
        let _ = read_request(&mut Cursor::new(&seed[..index]));
    }
}
