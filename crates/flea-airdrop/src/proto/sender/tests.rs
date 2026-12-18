use super::*;
use crate::proto::http::BodyKind;
use crate::proto::messages::{AskFile, AskResponse};

fn response(status: u16, body: &[u8]) -> Vec<u8> {
    http::response(status, &[], body)
}

fn file_offer() -> Offer {
    Offer::Files(vec![AskFile {
        name: "a.txt".into(),
        file_type: "public.plain-text".into(),
        size: Some(5),
        bom_path: "./a.txt".into(),
        is_directory: false,
    }])
}

fn drain(t: &mut Transfer) -> Vec<Action> {
    std::iter::from_fn(|| t.poll()).collect()
}

// spec: HTTP-6
#[test]
fn requests_only_known_paths() {
    let config = Config::new("Test", "0123456789ab");
    for request in [
        discover_request(),
        ask_request(&config, "ID", &file_offer()),
        upload_head("ID", Compressor::Gzip, 0),
    ] {
        let (head, _) = http::parse_request(&request, &http::Limits::default())
            .unwrap()
            .unwrap();
        assert!(["/Discover", "/Ask", "/Upload"].contains(&head.target.as_str()));
    }
}

#[test]
fn uploads_once_accepted() {
    let config = Config::new("Test", "0123456789ab");
    let mut t = Transfer::new(&config, "ID", &file_offer(), Some((Compressor::Gzip, 10)));
    let actions = drain(&mut t);
    assert!(matches!(actions[0], Action::Transmit(_)));
    assert_eq!(actions[1], Action::SetTimer(Some(ASK_TIMEOUT)));
    t.receive(&response(
        200,
        &plist::to_bytes(&AskResponse::default().to_plist()),
    ));
    let actions = drain(&mut t);
    let Some(Action::SendUpload(head)) = actions.last() else {
        panic!("{actions:?}")
    };
    let (head, _) = http::parse_request(head, &http::Limits::default())
        .unwrap()
        .unwrap();
    assert_eq!(head.headers.get("TransferID"), Some("ID"));
    assert_eq!(head.body, BodyKind::Length(10));
    t.upload_sent();
    t.receive(&response(200, b""));
    assert_eq!(
        drain(&mut t).last(),
        Some(&Action::Done(Outcome::Delivered))
    );
}

// spec: ASK-1
#[test]
fn anything_but_200_is_a_decline() {
    let config = Config::new("Test", "0123456789ab");
    for reply in [response(403, b""), response(500, b"")] {
        let mut t = Transfer::new(&config, "ID", &file_offer(), Some((Compressor::Gzip, 10)));
        drain(&mut t);
        t.receive(&reply);
        assert_eq!(drain(&mut t).last(), Some(&Action::Done(Outcome::Declined)));
    }
    let mut t = Transfer::new(&config, "ID", &file_offer(), Some((Compressor::Gzip, 10)));
    t.receive_eof();
    assert_eq!(drain(&mut t).last(), Some(&Action::Done(Outcome::Declined)));
    let mut t = Transfer::new(&config, "ID", &file_offer(), Some((Compressor::Gzip, 10)));
    t.timeout();
    assert_eq!(drain(&mut t).last(), Some(&Action::Done(Outcome::Declined)));
}

// spec: ASK-2a
#[test]
fn ask_timeout_outlasts_the_receivers() {
    assert!(ASK_TIMEOUT > crate::proto::receiver::ASK_TIMEOUT);
}

#[test]
fn reads_responses_in_pieces_and_skips_continue() {
    let mut reader = ResponseReader::new();
    let mut bytes = http::CONTINUE.to_vec();
    bytes.extend(response(200, b"abc"));
    for &b in &bytes[..bytes.len() - 1] {
        assert_eq!(reader.receive(&[b]), Ok(None));
    }
    let r = reader.receive(&bytes[bytes.len() - 1..]).unwrap().unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"abc"[..]));
}
