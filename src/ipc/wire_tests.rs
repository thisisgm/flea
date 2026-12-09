use super::*;
use std::io::Cursor;

#[test]
fn every_argument_is_data_on_one_line() {
    let request = Request::Call {
        target: "flea".into(),
        function: "path".into(),
        arguments: vec![
            " spaces \"quotes\"\nnewline\t\\backslash\0é".into(),
            "".into(),
        ],
    };
    let line = request.encode();
    assert_eq!(line.bytes().filter(|&byte| byte == b'\n').count(), 1);
    assert_eq!(Request::decode(&line).unwrap(), request);
    assert_eq!(
        Request::decode(&Request::Show.encode()).unwrap(),
        Request::Show
    );
}

#[test]
fn returns_printed_bytes_and_exit_code_without_losing_empty_or_multiline_values() {
    for reply in [
        Reply::value(""),
        Reply::value("a\nb\0é"),
        Reply::error(3, "FLEA_IPC_NOT_PORTED flea.palette"),
        Reply {
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        },
    ] {
        let line = reply.encode();
        assert_eq!(line.lines().count(), 1);
        assert_eq!(Reply::decode(&line).unwrap(), reply);
    }
}

#[test]
fn bounded_lines_refuse_truncation_invalid_utf8_and_oversize() {
    assert_eq!(
        read_line(&mut Cursor::new(b"one\ntwo\n"), 4).unwrap(),
        "one\n"
    );
    for bytes in [b"no newline".as_slice(), b"1234\n", b"\xff\n"] {
        assert!(read_line(&mut Cursor::new(bytes), 4).is_err());
    }
    for line in [
        "{}",
        "{\"call\":[]}",
        "{\"call\":[1,2]}",
        "{\"show\":true,\"call\":[]}",
        "{\"show\":false}",
    ] {
        assert!(Request::decode(line).is_err(), "{line}");
    }
    assert!(Reply::decode("{\"code\":256,\"stdout\":\"\",\"stderr\":\"\"}").is_err());
}

// Review g2-pk1-r2-1: a signal mid-read (SIGCHLD under a receive timeout, or Ctrl-Z then fg) is retried, never a failed call.
#[test]
fn an_interrupted_read_is_retried() {
    struct Interrupted<'a>(bool, Cursor<&'a [u8]>);
    impl io::Read for Interrupted<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            io::Read::read(&mut self.1, buf)
        }
    }
    impl io::BufRead for Interrupted<'_> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if std::mem::take(&mut self.0) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.1.fill_buf()
        }
        fn consume(&mut self, used: usize) {
            self.1.consume(used)
        }
    }
    let mut input = Interrupted(true, Cursor::new(b"one\n".as_slice()));
    assert_eq!(read_line(&mut input, 8).unwrap(), "one\n");
}

#[test]
fn a_large_first_agent_frame_can_declare_its_version_after_params() {
    let line = format!(
        "{{\"params\":[\"{}\"],\"id\":1,\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\"}}\n",
        "x".repeat(REQUEST_LIMIT),
    );
    let mut cursor = Cursor::new(line.as_bytes());
    let Incoming::Agent(Ok(request)) = read_incoming(&mut cursor) else {
        panic!("agent request went to the legacy lane");
    };
    assert_eq!(request.method, "agent.ping");
}

#[test]
fn a_legacy_call_is_rejected_when_its_key_follows_the_legacy_limit() {
    let padding = " ".repeat(REQUEST_LIMIT);
    let line = format!("{{{padding}\"call\":[\"flea\",\"path\"]}}\n");
    let mut cursor = Cursor::new(line);
    let Incoming::Legacy(Err(error)) = read_incoming(&mut cursor) else {
        panic!("oversized legacy call was accepted");
    };
    assert!(is_long_line(&error));
    assert!(cursor.position() as usize > REQUEST_LIMIT);
}

#[test]
fn a_large_first_agent_frame_can_follow_an_early_call_or_show_key() {
    for prefix in [r#""call":null"#, r#""show":false"#] {
        let line = format!(
            "{{{prefix},\"extra\":\"{}\",\"jsonrpc\":\"2.0\",\"method\":\"agent.ping\",\"id\":1}}\n",
            "x".repeat(REQUEST_LIMIT),
        );
        let mut cursor = Cursor::new(line.as_bytes());
        let Incoming::Agent(Ok(request)) = read_incoming(&mut cursor) else {
            panic!("json-rpc request after {prefix} was rejected as legacy");
        };
        assert_eq!(request.method, "agent.ping");
    }
}

#[test]
fn nested_or_quoted_protocol_markers_keep_legacy_errors_and_calls() {
    let line = "{\"call\":[\"flea\",\"path\",\"\\\"jsonrpc\\\":\\\"2.0\\\"\"]}\n";
    let Incoming::Legacy(Ok(request)) = read_incoming(&mut Cursor::new(line)) else {
        panic!("quoted data changed the protocol");
    };
    assert_eq!(Request::decode(line).unwrap(), request);

    let line = "{\"call\":[\"flea\",\"path\",{\"jsonrpc\":\"2.0\"}]}\n";
    let Incoming::Legacy(Err(error)) = read_incoming(&mut Cursor::new(line)) else {
        panic!("nested object changed the protocol");
    };
    assert_eq!(error.to_string(), Request::decode(line).unwrap_err());

    let line = format!(
        "{{\"call\":[\"flea\",\"path\",\"{}\"]}}\n",
        "x".repeat(REQUEST_LIMIT)
    );
    let mut cursor = Cursor::new(line);
    let Incoming::Legacy(Err(error)) = read_incoming(&mut cursor) else {
        panic!("oversized legacy call was accepted");
    };
    assert!(is_long_line(&error));
    assert!(cursor.position() as usize > REQUEST_LIMIT);
}

#[test]
fn a_partial_agent_frame_tells_a_reset_from_eof() {
    struct Reset<'a>(Cursor<&'a [u8]>);
    impl io::Read for Reset<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            io::Read::read(&mut self.0, buf)
        }
    }
    impl io::BufRead for Reset<'_> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.0.position() as usize == self.0.get_ref().len() {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            self.0.fill_buf()
        }
        fn consume(&mut self, used: usize) {
            self.0.consume(used)
        }
    }
    let partial = b"{\"jsonrpc\":\"2.0\",".as_slice();
    let Incoming::Agent(Err(ReadError::Io(error))) =
        read_incoming(&mut Reset(Cursor::new(partial)))
    else {
        panic!("a reset mid-frame was not an I/O error");
    };
    assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
    let Incoming::Agent(Err(ReadError::Protocol(fault))) = read_incoming(&mut Cursor::new(partial))
    else {
        panic!("a partial frame at EOF was not a protocol fault");
    };
    assert_eq!(fault.error.code, agent_wire::PARSE_ERROR);
}
