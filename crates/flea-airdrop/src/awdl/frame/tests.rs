use super::*;
use std::vec;

const A: MacAddr = MacAddr([0x02, 0, 0, 0, 0, 0x01]);
const B: MacAddr = MacAddr([0x86, 0x08, 0x04, 0x8a, 0x2b, 0xf4]);

// spec: AWDL-13, T-AWDL-2
#[test]
fn a_data_frame_matches_the_golden_bytes() {
    let packet = [0x60, 0, 0, 0, 0, 0, 0x3b, 0x40];
    let frame = data_frame(A, B, 0x123, 7, &packet);
    #[rustfmt::skip]
    let golden = vec![
        0x08, 0x00, 0x00, 0x00,                         // data, duration 0
        0x86, 0x08, 0x04, 0x8a, 0x2b, 0xf4,             // receiver
        0x02, 0x00, 0x00, 0x00, 0x00, 0x01,             // transmitter
        0x00, 0x25, 0x00, 0xff, 0x94, 0x73,             // AWDL's BSSID
        0x30, 0x12,                                     // sequence 0x123
        0xaa, 0xaa, 0x03, 0x00, 0x17, 0xf2, 0x08, 0x00, // LLC/SNAP, AWDL
        0x03, 0x04, 0x07, 0x00, 0x00, 0x00, 0x86, 0xdd, // head, seq, pad, IPv6
        0x60, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x40, // the packet
    ];
    assert_eq!(frame, golden);
    let Received::Data {
        header,
        amsdu,
        body,
    } = parse(&frame).unwrap()
    else {
        panic!("not data");
    };
    assert_eq!(
        (header.src, header.dst, header.seq, amsdu),
        (A, B, 0x123, false)
    );
    let m = msdus(&header, amsdu, body).unwrap();
    assert_eq!(
        m,
        vec![Msdu {
            dst: B,
            src: A,
            ethertype: 0x86dd,
            payload: &packet
        }]
    );
}

// spec: AWDL-3
#[test]
fn action_frames_round_trip() {
    let frame = action_frame(A, 5, subtype::MIF, 0xdead_beef, |out| {
        out.extend_from_slice(&[21, 2, 0, 0x34, 1]);
    });
    assert_eq!(
        frame[HEADER_LEN..HEADER_LEN + 8],
        [127, 0x00, 0x17, 0xf2, 8, 0x10, 3, 0]
    );
    match parse(&frame).unwrap() {
        Received::Action {
            header,
            subtype,
            phy_tx,
            target_tx,
            tlvs,
        } => {
            assert_eq!((header.src, header.dst), (A, MacAddr::BROADCAST));
            assert_eq!(subtype, subtype::MIF);
            assert_eq!((phy_tx, target_tx), (0xdead_beef, 0xdead_beef));
            assert_eq!(tlvs, [21, 2, 0, 0x34, 1]);
        }
        other => panic!("{other:?}"),
    }
    // Another vendor's action frame, or another AWDL subtype, isn't ours.
    let mut other = frame.clone();
    other[HEADER_LEN + 3] = 0xf3;
    assert_eq!(parse(&other), Ok(Received::Other));
    let mut other = frame;
    other[HEADER_LEN + 6] = 1;
    assert_eq!(parse(&other), Ok(Received::Other));
}

// spec: AWDL-14
#[test]
fn amsdus_unpack_with_a_bound() {
    let p1 = [0x60, 1, 2];
    let p2 = [0x60, 3, 4, 5, 6];
    let frame = amsdu_frame(B, A, 1, 10, &[&p1, &p2]);
    let Received::Data {
        header,
        amsdu,
        body,
    } = parse(&frame).unwrap()
    else {
        panic!("not data");
    };
    assert!(amsdu);
    let m = msdus(&header, amsdu, body).unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].src, m[0].dst, m[0].payload), (B, A, &p1[..]));
    assert_eq!(m[1].payload, &p2[..]);

    let many: Vec<&[u8]> = vec![&p1; MAX_AMSDU_SUBFRAMES + 1];
    let frame = amsdu_frame(B, A, 1, 10, &many);
    let Received::Data {
        header,
        amsdu,
        body,
    } = parse(&frame).unwrap()
    else {
        panic!("not data");
    };
    assert!(msdus(&header, amsdu, body).is_err());
    let ok = amsdu_frame(B, A, 1, 10, &many[..MAX_AMSDU_SUBFRAMES]);
    let Received::Data {
        header,
        amsdu,
        body,
    } = parse(&ok).unwrap()
    else {
        panic!("not data");
    };
    assert_eq!(
        msdus(&header, amsdu, body).unwrap().len(),
        MAX_AMSDU_SUBFRAMES
    );
    // A subframe longer than what's left.
    let mut short = ok.clone();
    short.truncate(short.len() - 1);
    let Received::Data {
        header,
        amsdu,
        body,
    } = parse(&short).unwrap()
    else {
        panic!("not data");
    };
    assert_eq!(msdus(&header, amsdu, body), Err(Error::Truncated));
}

#[test]
fn control_frames_arent_awdl_or_malformed() {
    // An ACK, 10 bytes: frame control, duration, receiver.
    let ack = [0xd4, 0x00, 0x00, 0x00, 0x86, 0x08, 0x04, 0x8a, 0x2b, 0xf4];
    assert_eq!(parse(&ack), Ok(Received::Other));
    // An RTS, 16 bytes, with a transmitter too.
    let mut rts = vec![0xb4, 0x00, 0x00, 0x00];
    rts.extend_from_slice(&B.0);
    rts.extend_from_slice(&A.0);
    assert_eq!(parse(&rts), Ok(Received::Other));
    // A management frame that short still is.
    let mut short = vec![0xd0, 0x00, 0x00, 0x00];
    short.extend_from_slice(&B.0);
    assert_eq!(parse(&short), Err(Error::Truncated));
    // An action frame with no category.
    let mut empty = Vec::new();
    put_header(&mut empty, fc::ACTION, B, A, 0);
    assert_eq!(parse(&empty), Ok(Received::Other));
}

#[test]
fn data_off_awdls_bssid_or_through_an_ap_isnt_awdl() {
    let mut frame = data_frame(A, B, 0, 0, &[0x60]);
    frame[1] = 0x01; // to DS
    assert_eq!(parse(&frame), Ok(Received::Other));
    let mut frame = data_frame(A, B, 0, 0, &[0x60]);
    frame[16] = 0x02;
    assert_eq!(parse(&frame), Ok(Received::Other));
    let mut frame = data_frame(A, B, 0, 0, &[0x60]);
    frame[1] = 0x40; // protected
    assert_eq!(parse(&frame), Ok(Received::Other));
}

// spec: AWDL-15
#[test]
fn addba_requests_are_answered_with_success() {
    let mut req = Vec::new();
    put_header(&mut req, fc::ACTION, A, B, 3);
    // Dialog 9, TID 5, window 256 (capped to 64), timeout 0.
    req.extend_from_slice(&[3, 0, 9]);
    let params: u16 = (256 << 6) | (5 << 2) | 0x0003;
    req.extend_from_slice(&params.to_le_bytes());
    req.extend_from_slice(&[0, 0, 0, 0]);
    let Received::AddBaRequest {
        header,
        token,
        params,
        timeout,
    } = parse(&req).unwrap()
    else {
        panic!("not ADDBA");
    };
    assert_eq!((header.src, token, timeout), (B, 9, 0));
    let resp = addba_response(A, B, 4, token, params, timeout);
    let body = &resp[HEADER_LEN..];
    assert_eq!(&body[..5], &[3, 1, 9, 0, 0]);
    let p = u16::from_le_bytes([body[5], body[6]]);
    assert_eq!(((p >> 2) & 0xf, p & 0x3, p >> 6), (5, 0x2, 64));
    assert_eq!(&resp[4..10], &B.0);
}
