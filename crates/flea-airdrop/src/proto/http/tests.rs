use super::*;

fn request(text: &str) -> Result<Option<(RequestHead, usize)>, Error> {
    parse_request(text.as_bytes(), &Limits::default())
}

fn body(kind: BodyKind, input: &[u8]) -> Result<Vec<u8>, Error> {
    let mut decoder = BodyDecoder::new(kind, 1 << 20, &Limits::default())?;
    let mut out = Vec::new();
    let mut pos = 0;
    while !decoder.is_done() {
        let step = decoder.decode(&input[pos..])?;
        out.extend_from_slice(&input[pos..][step.data]);
        if step.consumed == 0 {
            return Err(Error::Truncated);
        }
        pos += step.consumed;
    }
    Ok(out)
}

#[test]
fn parses_finder_ask_head() {
    let text = "POST /Ask HTTP/1.1\r\nUser-Agent: AirDrop/1.0\r\nContent-Type: application/octet-stream\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\n\r\nrest";
    let (head, n) = request(text).unwrap().unwrap();
    assert_eq!(head.method, "POST");
    assert_eq!(head.target, "/Ask");
    assert_eq!(head.body, BodyKind::Chunked);
    assert_eq!(
        head.headers.get("content-type"),
        Some("application/octet-stream")
    );
    assert_eq!(&text[n..], "rest");
}

#[test]
fn declines_with_a_reason_phrase() {
    assert!(response(401, &[], b"").starts_with(b"HTTP/1.1 401 Unauthorized\r\n"));
}

#[test]
fn waits_for_a_whole_head() {
    assert_eq!(request("POST /Ask HTTP/1.1\r\nUser-Agent: x\r\n"), Ok(None));
}

// spec: SEC-7
#[test]
fn rejects_ambiguous_framing() {
    for text in [
        "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 1, 1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n",
        "POST / HTTP/1.1\r\nContent-Length : 1\r\n\r\n",
        "POST / HTTP/1.1\r\nX: a\r\n b\r\n\r\n",
        "POST / HTTP/1.1\nContent-Length: 1\r\n\r\n",
        "POST / HTTP/1.1\r\nX: a\rb\r\n\r\n",
        "POST  / HTTP/1.1\r\n\r\n",
        "POST / HTTP/1.0\r\n\r\n",
        "POST http://x/ HTTP/1.1\r\n\r\n",
        "\r\nPOST / HTTP/1.1\r\n\r\n",
    ] {
        assert!(
            matches!(request(text), Err(Error::Malformed(_))),
            "accepted {text:?}"
        );
    }
}

// spec: SEC-7
#[test]
fn caps_head_size_and_header_count() {
    let long = format!("POST / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(20000));
    assert_eq!(request(&long), Err(Error::HeadTooLarge));
    let endless = format!("POST / HTTP/1.1\r\nX: {}", "a".repeat(20000));
    assert_eq!(request(&endless), Err(Error::HeadTooLarge));
    let many = format!("POST / HTTP/1.1\r\n{}\r\n", "X: a\r\n".repeat(100));
    assert_eq!(request(&many), Err(Error::TooManyHeaders));
}

// spec: HTTP-2a, UP-1a
#[test]
fn decodes_both_framings() {
    assert_eq!(body(BodyKind::Length(5), b"helloXX").unwrap(), b"hello");
    assert_eq!(
        body(
            BodyKind::Chunked,
            b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\nX-Trailer: 1\r\n\r\n"
        )
        .unwrap(),
        b"hello world"
    );
    assert_eq!(body(BodyKind::Chunked, b"0\r\n\r\n").unwrap(), b"");
}

#[test]
fn decodes_byte_by_byte() {
    let input = b"5\r\nhello\r\nA\r\n0123456789\r\n0\r\n\r\n";
    let mut decoder = BodyDecoder::new(BodyKind::Chunked, 100, &Limits::default()).unwrap();
    let mut buf = Vec::new();
    let mut out = Vec::new();
    for &b in input {
        buf.push(b);
        loop {
            let step = decoder.decode(&buf).unwrap();
            out.extend_from_slice(&buf[step.data.clone()]);
            buf.drain(..step.consumed);
            if step.consumed == 0 || decoder.is_done() {
                break;
            }
        }
    }
    assert!(decoder.is_done());
    assert_eq!(out, b"hello0123456789");
}

// spec: SEC-7
#[test]
fn rejects_bad_chunks() {
    for input in [
        &b"-1\r\n"[..],
        b"x\r\n",
        b" 5\r\nhello\r\n",
        b"5 x\r\nhello\r\n",
        b"5\r\nhelloXX",
        b"5\nhello\r\n",
        b"11111111111111111\r\n",
    ] {
        assert!(
            matches!(body(BodyKind::Chunked, input), Err(Error::Malformed(_))),
            "accepted {input:?}"
        );
    }
}

// spec: SEC-3
#[test]
fn caps_body_size() {
    let limits = Limits::default();
    assert_eq!(
        BodyDecoder::new(BodyKind::Length(11), 10, &limits).err(),
        Some(Error::BodyTooLarge)
    );
    let mut chunked = BodyDecoder::new(BodyKind::Chunked, 10, &limits).unwrap();
    assert_eq!(chunked.decode(b"b\r\n"), Err(Error::BodyTooLarge));
    let mut until_close = BodyDecoder::new(BodyKind::UntilClose, 10, &limits).unwrap();
    assert_eq!(until_close.decode(&[0; 11]), Err(Error::BodyTooLarge));
}

// spec: SEC-7
#[test]
fn caps_trailer_size() {
    let limits = Limits {
        max_head: 64,
        ..Limits::default()
    };
    // Trailer lines that each fill what's left of the cap, so the count
    // lands exactly on it, then past it.
    for line in [64, 63, 62] {
        let mut input = b"0\r\n".to_vec();
        input.extend(format!("X: {}\r\n", "a".repeat(line - 3)).bytes());
        input.extend(format!("Y: {}\r\n", "b".repeat(64)).bytes());
        input.extend(b"\r\n");
        let mut decoder = BodyDecoder::new(BodyKind::Chunked, 10, &limits).unwrap();
        assert_eq!(decoder.decode(&input), Err(Error::HeadTooLarge));
    }
}

// spec: SEC-3
#[test]
fn stays_consistent_after_a_body_too_large() {
    // A rejected step leaves the total where it was, so the limit
    // arithmetic can't underflow if the caller keeps going.
    let mut decoder = BodyDecoder::new(BodyKind::UntilClose, 10, &Limits::default()).unwrap();
    assert_eq!(decoder.decode(&[0; 11]), Err(Error::BodyTooLarge));
    assert_eq!(decoder.total(), 0);
    assert_eq!(decoder.decode(&[0; 4]).map(|s| s.data), Ok(0..4));
    assert_eq!(decoder.total(), 4);
}

#[test]
fn truncated_bodies_fail_at_close() {
    let mut decoder = BodyDecoder::new(BodyKind::Length(10), 10, &Limits::default()).unwrap();
    decoder.decode(b"short").unwrap();
    assert_eq!(decoder.finish(), Err(Error::Truncated));
}

#[test]
fn parses_responses() {
    let (head, _) = parse_response(
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc",
        &Limits::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!((head.status, head.body), (200, BodyKind::Length(3)));
    let (head, _) = parse_response(b"HTTP/1.1 403\r\n\r\n", &Limits::default())
        .unwrap()
        .unwrap();
    assert_eq!((head.status, head.body), (403, BodyKind::UntilClose));
    let (head, _) = parse_response(CONTINUE, &Limits::default())
        .unwrap()
        .unwrap();
    assert_eq!((head.status, head.body), (100, BodyKind::Length(0)));
}
