use super::super::{build, validate, MAX_FRAME};
use super::*;
use crate::proto::mdns::{Browser, Service, RECEIVER_FLAGS};
use crate::radio::types::MacAddr;

const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);

fn service() -> Service {
    Service {
        instance: "abcd12340000".into(),
        host: "flea-abcd12340000".into(),
        port: 8770,
        addr: OWN.link_local(),
        flags: RECEIVER_FLAGS,
    }
}

/// What the daemon makes of a message framed for the link.
fn sent(dns: &[u8]) -> Option<Content> {
    let frame = build(OWN, OWN.link_local(), 7, dns).unwrap();
    assert_eq!(frame[14..24], [0xaa, 0xaa, 3, 0, 0x17, 0xf2, 8, 0, 3, 4]);
    assert_eq!(frame[24..30], [7, 0, 0, 0, 0x86, 0xdd]);
    validate(&frame, OWN, OWN.link_local())
}

fn question(name: Name, qtype: u16) -> Question {
    Question {
        name,
        qtype,
        unicast: false,
    }
}

fn query(questions: Vec<Question>) -> Message {
    Message {
        questions,
        ..Message::default()
    }
}

fn response(answers: Vec<Record>, additional: Vec<Record>) -> Message {
    Message {
        response: true,
        answers,
        additional,
        ..Message::default()
    }
}

#[test]
fn an_announcement_and_its_goodbye_are_told_apart() {
    let service = service();
    assert_eq!(
        sent(&service.announcement()),
        Some(Content::Announcement(service.records()))
    );
    assert_eq!(sent(&service.goodbye()), Some(Content::Goodbye));
}

#[test]
fn a_browsers_own_queries_pass() {
    let start = std::time::Instant::now();
    let mut browser = Browser::new(start);
    let mut at = browser.next_timer();
    assert_eq!(sent(&browser.on_timer(at).unwrap()), Some(Content::Query));
    // With an instance and then its host unresolved, it asks for those too.
    for known in [1, 2] {
        let heard = response(service().records()[..known].to_vec(), Vec::new());
        browser.handle(&heard, at);
        at = browser.next_timer();
        let asked = browser.on_timer(at).unwrap();
        assert!(Message::decode(&asked).unwrap().questions.len() > 1);
        assert_eq!(sent(&asked), Some(Content::Query));
    }
}

#[test]
fn every_reply_a_receiver_gives_passes_with_nsec_for_ipv4() {
    let service = service();
    let host = Name::host(&service.host);
    for asked in [
        vec![question(Name::service(), rtype::PTR)],
        vec![question(Name::instance(&service.instance), rtype::ANY)],
        vec![question(host.clone(), rtype::AAAA)],
        vec![question(host.clone(), rtype::A)],
        vec![
            question(host.clone(), rtype::A),
            question(host, rtype::AAAA),
        ],
    ] {
        let reply = service.answer(&query(asked.clone()), false).unwrap();
        assert_eq!(sent(&reply.message), Some(Content::Response), "{asked:?}");
    }
}

#[test]
fn a_query_asks_only_about_airdrop() {
    let ours = || question(Name::service(), rtype::PTR);
    let other = Name::new(&["_ssh", "_tcp", "local"]);
    for asked in [
        vec![question(other, rtype::PTR)],
        vec![question(Name::service(), rtype::ANY)],
        vec![question(Name::new(&["example", "com"]), rtype::AAAA)],
        vec![question(Name::host("mac"), rtype::A)],
        vec![ours(), question(Name::host("mac"), rtype::TXT)],
        vec![],
    ] {
        assert_eq!(sent(&query(asked.clone()).encode()), None, "{asked:?}");
    }
    let mut carrying = query(vec![ours()]);
    carrying.answers = service().records();
    assert_eq!(sent(&carrying.encode()), None);
}

#[test]
fn a_response_holds_only_this_links_own_records() {
    let records = service().records();
    let changed = |at: usize, change: &dyn Fn(&mut Record)| {
        let mut records = records.clone();
        change(&mut records[at]);
        sent(&response(records, Vec::new()).encode())
    };
    let elsewhere = changed(3, &|r| r.data = RData::Aaaa("fe80::1".parse().unwrap()));
    assert_eq!(elsewhere, None, "another address");
    let renamed = changed(0, &|r| r.name = Name::new(&["_ssh", "_tcp", "local"]));
    assert_eq!(renamed, None, "another service");
    let unusable = changed(1, &|r| {
        r.data = RData::Srv {
            priority: 0,
            weight: 0,
            port: 0,
            target: Name::host("flea"),
        }
    });
    assert_eq!(unusable, None, "no port");
    let ipv4 = changed(3, &|r| {
        r.rtype = rtype::A;
        r.data = RData::Other(vec![10, 0, 0, 1]);
    });
    assert_eq!(ipv4, None, "an IPv4 address");

    let mut nsec = Record {
        name: Name::host("flea"),
        rtype: rtype::NSEC,
        cache_flush: true,
        ttl: 120,
        data: RData::Other(negative_host(&Name::host("flea"))),
    };
    let only = |record: &Record| sent(&response(vec![record.clone()], Vec::new()).encode());
    assert_eq!(only(&nsec), Some(Content::Response));
    nsec.data = RData::Other(negative_host(&Name::host("mac")));
    assert_eq!(only(&nsec), None, "proof about another host");

    let crowd = vec![records[0].clone(); MAX_RECORDS + 1];
    assert_eq!(sent(&response(crowd.clone(), Vec::new()).encode()), None);
    let few = vec![records[0].clone()];
    assert_eq!(sent(&response(few, crowd).encode()), None);
    assert_eq!(sent(&response(Vec::new(), records).encode()), None);
}

#[test]
fn nothing_but_the_canonical_encoding_passes() {
    let good = service().announcement();
    let mut trailing = good.clone();
    trailing.push(0);
    assert_eq!(sent(&trailing), None);
    // A message ID, a truncation flag, a recursion flag and an error code.
    for (at, bits) in [(1, 1), (2, 0x02), (2, 0x01), (3, 0x03)] {
        let mut altered = good.clone();
        altered[at] |= bits;
        assert_eq!(sent(&altered), None, "{at}");
    }
    let mut asked = query(vec![question(Name::service(), rtype::PTR)]);
    asked.id = 9;
    assert_eq!(sent(&asked.encode()), None);
    for len in 12..good.len() {
        assert_eq!(sent(&good[..len]), None, "{len}");
    }
}

#[test]
fn a_frame_from_another_station_or_out_of_bounds_is_refused() {
    let dns = service().announcement();
    let frame = build(OWN, OWN.link_local(), 0, &dns).unwrap();
    let other = MacAddr([2; 6]);
    assert_eq!(validate(&frame, other, OWN.link_local()), None);
    assert_eq!(validate(&frame, OWN, other.link_local()), None);
    for len in 0..frame.len() {
        assert_eq!(validate(&frame[..len], OWN, OWN.link_local()), None);
    }
    assert!(build(OWN, OWN.link_local(), 0, &[0; 11]).is_err());
    assert!(build(OWN, OWN.link_local(), 0, &vec![0; MAX_FRAME]).is_err());
}
