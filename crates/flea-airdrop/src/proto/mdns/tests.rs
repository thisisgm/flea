use super::*;

/// The bursts owly-radio asks for: sharing the AP's channel, and fixed
/// to one.
const SHARED: Burst = Burst {
    count: 3,
    interval: Duration::from_millis(50),
    pause: Duration::from_secs(3),
};
const FIXED: Burst = Burst {
    count: 64,
    interval: Duration::from_micros(16_400),
    pause: Duration::from_secs(3),
};

/// When an announcer sends, over `limit`, stepping to each timer.
fn announcements(burst: Option<Burst>, limit: Duration) -> Vec<Duration> {
    let start = Instant::now();
    let mut a = Announcer::new(burst, start);
    let mut sent = Vec::new();
    while let Some(at) = a.next_timer() {
        if at - start > limit {
            break;
        }
        assert!(a.on_timer(at));
        assert!(!a.on_timer(at), "one announcement per timer");
        sent.push(at - start);
    }
    sent
}

#[test]
fn announces_twice_without_a_burst() {
    let sent = announcements(None, Duration::from_secs(60));
    assert_eq!(sent, [Duration::ZERO, Duration::from_secs(1)]);
}

// spec: MDNS-7
#[test]
fn bursts_repeat_for_the_whole_session() {
    let ms = Duration::from_millis;
    let sent = announcements(Some(SHARED), Duration::from_secs(7));
    assert_eq!(
        sent,
        [0, 50, 100, 3100, 3150, 3200, 6200, 6250, 6300].map(ms)
    );
    let sent = announcements(Some(FIXED), Duration::from_secs(60));
    let bursts = sent.windows(2).filter(|w| w[1] - w[0] >= ms(3000)).count() + 1;
    assert_eq!(sent.len(), 64 * bursts);
    // Each burst takes 63 intervals, about 1 s, before its pause.
    assert_eq!(bursts, 15);
    assert_eq!(sent[1] - sent[0], Duration::from_micros(16_400));
}

#[test]
fn an_empty_burst_still_announces() {
    let burst = Burst { count: 0, ..SHARED };
    assert_eq!(announcements(Some(burst), Duration::from_secs(4)).len(), 2);
}

fn service() -> Service {
    Service {
        instance: "3fa9c01b22de".into(),
        host: "owly-3fa9c01b22de".into(),
        port: 8770,
        addr: "fe80::1".parse().unwrap(),
        flags: RECEIVER_FLAGS,
    }
}

#[test]
fn messages_round_trip() {
    let message = Message::decode(&service().announcement()).unwrap();
    assert_eq!(message.answers, service().records());
    assert_eq!(Message::decode(&message.encode()).unwrap(), message);
}

#[test]
fn decodes_compressed_names() {
    // A PTR answer whose target points back at the question's name.
    let mut m = vec![0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
    encode_name(&Name::service(), &mut m);
    m.extend_from_slice(&[0, 12, 0, 1]);
    m.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 10, 0, 7]);
    m.extend_from_slice(&[4, b'i', b'n', b's', b't', 0xc0, 12]);
    let message = Message::decode(&m).unwrap();
    assert_eq!(message.answers[0].name, Name::service());
    assert_eq!(message.answers[0].data, RData::Ptr(Name::instance("inst")));
}

#[test]
fn rejects_pointer_loops_and_truncation() {
    let mut m = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    m.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1]);
    assert_eq!(
        Message::decode(&m),
        Err(Error("forward compression pointer"))
    );
    let good = service().announcement();
    for len in 0..good.len() {
        assert!(Message::decode(&good[..len]).is_err());
    }
}

// spec: MDNS-1, MDNS-5
#[test]
fn publishes_the_airdrop_records() {
    let records = service().records();
    assert_eq!(records[0].name.to_string(), "_airdrop._tcp.local.");
    assert_eq!(records[0].data, RData::Ptr(Name::instance("3fa9c01b22de")));
    assert!(
        matches!(&records[1].data, RData::Srv { port: 8770, target, .. } if target.to_string() == "owly-3fa9c01b22de.local.")
    );
    assert_eq!(records[2].data, RData::Txt(vec![b"flags=137".to_vec()]));
    assert_eq!(records[3].data, RData::Aaaa("fe80::1".parse().unwrap()));
    assert_ne!(
        RECEIVER_FLAGS & (SUPPORTS_PIPELINING | SUPPORTS_MIXED_TYPES),
        0
    );
    assert_eq!(RECEIVER_FLAGS & SUPPORTS_DVZIP, 0);
    assert_ne!(RECEIVER_FLAGS & SUPPORTS_URL, 0);
}

#[test]
fn goodbye_withdraws_every_record() {
    let bye = Message::decode(&service().goodbye()).unwrap();
    assert!(bye.response);
    assert_eq!(bye.answers.len(), 4);
    assert!(
        bye.answers.iter().all(|r| r.ttl == 0),
        "RFC 6762 10.1: a goodbye carries TTL 0"
    );
}

#[test]
fn answers_queries() {
    let query = |name: Name, qtype| Message {
        questions: vec![Question {
            name,
            qtype,
            unicast: false,
        }],
        ..Message::default()
    };
    let s = service();
    let reply = s
        .answer(&query(Name::service(), rtype::PTR), false)
        .unwrap();
    let m = Message::decode(&reply.message).unwrap();
    assert_eq!(m.answers.len(), 1);
    assert_eq!(m.additional.len(), 3);
    assert!(!reply.unicast);
    assert!(s
        .answer(
            &query(Name::new(&["_other", "_tcp", "local"]), rtype::PTR),
            false
        )
        .is_none());
    let legacy = s
        .answer(&query(Name::host(&s.host), rtype::AAAA), true)
        .unwrap();
    let m = Message::decode(&legacy.message).unwrap();
    assert!(legacy.unicast && m.questions.len() == 1 && m.answers[0].ttl == 10);
}

#[test]
fn an_ipv4_question_is_answered_with_proof_of_ipv6_only() {
    let s = service();
    let ask = |types: &[u16]| {
        let query = Message {
            questions: types
                .iter()
                .map(|qtype| Question {
                    name: Name::host(&s.host),
                    qtype: *qtype,
                    unicast: false,
                })
                .collect(),
            ..Message::default()
        };
        Message::decode(&s.answer(&query, false).unwrap().message).unwrap()
    };
    let m = ask(&[rtype::A]);
    assert_eq!(m.answers.len(), 1);
    let nsec = &m.answers[0];
    assert_eq!((nsec.rtype, nsec.ttl, nsec.cache_flush), (47, 120, true));
    assert_eq!(nsec.name, Name::host(&s.host));
    let mut data = b"\x11owly-3fa9c01b22de\x05local\0".to_vec();
    data.extend_from_slice(&[0, 4, 0, 0, 0, 8]);
    assert_eq!(nsec.data, RData::Other(data));
    assert_eq!(m.additional, s.records()[3..]);
    // Asked for both, it answers both, and repeats neither.
    let m = ask(&[rtype::A, rtype::AAAA]);
    assert_eq!(m.answers.len(), 2);
    assert!(m.additional.is_empty());
    let m = ask(&[rtype::AAAA]);
    assert_eq!(m.answers, s.records()[3..]);
}

// spec: MDNS-6
#[test]
fn browser_reports_only_resolved_instances() {
    let start = Instant::now();
    let mut b = Browser::new(start);
    let s = service();
    let records = s.records();
    let response = |answers: Vec<Record>| Message {
        response: true,
        answers,
        ..Message::default()
    };
    // PTR and SRV alone aren't enough.
    b.handle(&response(records[..3].to_vec()), start);
    assert_eq!(b.poll_event(), None);
    let q = Message::decode(&b.on_timer(start + Duration::from_secs(1)).unwrap()).unwrap();
    assert!(q.questions.iter().any(|q| q.qtype == rtype::AAAA));
    b.handle(&response(records[3..].to_vec()), start);
    assert_eq!(
        b.poll_event(),
        Some(BrowseEvent::Found(Found {
            instance: s.instance.clone(),
            host: s.host.clone(),
            port: 8770,
            addr: s.addr,
            flags: RECEIVER_FLAGS,
        }))
    );
    // A goodbye removes it a second later.
    let bye = Message::decode(&s.goodbye()).unwrap();
    b.handle(&bye, start);
    assert_eq!(b.poll_event(), None);
    b.on_timer(start + Duration::from_secs(2));
    assert_eq!(b.poll_event(), Some(BrowseEvent::Lost(s.instance)));
}

// spec: NET-2, SEC-11
#[test]
fn browser_caps_ttls_and_ignores_routable_addresses() {
    let start = Instant::now();
    let mut b = Browser::new(start);
    let s = service();
    let mut records = s.records();
    for r in &mut records {
        r.ttl = u32::MAX;
        if let RData::Aaaa(addr) = &mut r.data {
            *addr = "2001:db8::1".parse().unwrap();
        }
    }
    let response = Message {
        response: true,
        answers: records.clone(),
        ..Message::default()
    };
    b.handle(&response, start);
    assert_eq!(b.poll_event(), None);

    for r in &mut records {
        if let RData::Aaaa(addr) = &mut r.data {
            *addr = s.addr;
        }
    }
    b.handle(
        &Message {
            response: true,
            answers: records,
            ..Message::default()
        },
        start,
    );
    assert!(matches!(b.poll_event(), Some(BrowseEvent::Found(f)) if f.addr == s.addr));
    b.on_timer(start + MAX_TTL + Duration::from_secs(1));
    assert_eq!(b.poll_event(), Some(BrowseEvent::Lost(s.instance)));
}
