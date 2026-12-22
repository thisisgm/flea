use super::*;
use crate::proto::mdns::{rtype, Name, Question, RECEIVER_FLAGS};

/// Loopback stands in for the link; nothing is expected to cross it.
fn loopback(framed: mpsc::Sender<Framed>) -> Mdns {
    Mdns::new(1).with_framed(Some(framed))
}

fn service() -> Service {
    Service {
        instance: "abcd12340000".into(),
        host: "flea-abcd12340000".into(),
        port: 8770,
        addr: "fe80::1".parse().unwrap(),
        flags: RECEIVER_FLAGS,
    }
}

async fn next(framed: &mut mpsc::Receiver<Framed>) -> Message {
    let next = tokio::time::timeout(Duration::from_secs(5), framed.recv()).await;
    match next.unwrap().unwrap() {
        Framed::Message(bytes) => Message::decode(&bytes).unwrap(),
        Framed::Goodbye(bytes) => {
            let goodbye = Message::decode(&bytes).unwrap();
            assert!(goodbye.answers.iter().all(|record| record.ttl == 0));
            goodbye
        }
    }
}

#[tokio::test]
async fn a_browse_hands_its_queries_to_the_framed_path() {
    let (tx, mut framed) = mpsc::channel(4);
    let browse = loopback(tx).browse().await.unwrap();
    let query = next(&mut framed).await;
    assert!(!query.response);
    assert_eq!(query.questions[0].name, Name::service());
    assert_eq!(query.questions[0].qtype, rtype::PTR);
    drop(browse);
    // The sender goes with the browse, so whoever frames can end too.
    let end = tokio::time::timeout(Duration::from_secs(5), async {
        while framed.recv().await.is_some() {}
    });
    end.await.unwrap();
}

#[tokio::test]
async fn a_responder_frames_its_replies_and_goodbye_but_not_a_legacy_reply() {
    let (tx, mut framed) = mpsc::channel(4);
    let mdns = loopback(tx);
    let shared = mdns.socket();
    let (stop, stopped) = oneshot::channel();
    let (withdrawn, done) = oneshot::channel();
    // Its own port, so no responder on this computer is involved.
    let socket = UdpSocket::bind("[::1]:0").await.unwrap();
    let here = socket.local_addr().unwrap();
    let task = tokio::spawn(mdns.respond(socket, service(), stopped, withdrawn));
    let ask = Message {
        questions: vec![Question {
            name: Name::host("flea-abcd12340000"),
            qtype: rtype::A,
            unicast: false,
        }],
        ..Message::default()
    }
    .encode();
    let legacy = UdpSocket::bind("[::1]:0").await.unwrap();
    legacy.send_to(&ask, here).await.unwrap();
    let mut buf = [0; 512];
    let reply = tokio::time::timeout(Duration::from_secs(5), legacy.recv_from(&mut buf));
    let (n, _) = reply.await.unwrap().unwrap();
    let reply = Message::decode(&buf[..n]).unwrap();
    assert_eq!(reply.answers[0].rtype, rtype::NSEC);
    assert!(framed.try_recv().is_err());

    // Shares the port, as other tests and responders have it as well.
    if let Ok(peer) = shared {
        peer.send_to(&ask, here).await.unwrap();
        let reply = next(&mut framed).await;
        assert_eq!(reply.answers[0].rtype, rtype::NSEC);
        assert_eq!(reply.additional[0].rtype, rtype::AAAA);
    }

    stop.send(()).unwrap();
    assert!(!next(&mut framed).await.answers.is_empty());
    let _ = done.await;
    task.await.unwrap();
}

#[test]
fn a_full_framed_queue_never_blocks() {
    let (tx, mut framed) = mpsc::channel(1);
    let mdns = loopback(tx);
    mdns.frame(b"first");
    mdns.frame(b"second");
    let first = Framed::Message(b"first".to_vec());
    assert_eq!(framed.try_recv().unwrap(), first);
    assert!(framed.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_goodbye_waits_for_room_in_a_full_framed_queue_but_not_for_ever() {
    let (tx, mut framed) = mpsc::channel(1);
    let mdns = loopback(tx);
    mdns.frame(b"reply");
    let taken = async {
        tokio::time::sleep(GOODBYE_WAIT / 2).await;
        let reply = framed.recv().await;
        let goodbye = tokio::time::timeout(GOODBYE_WAIT, framed.recv()).await;
        (reply, goodbye.expect("the goodbye"))
    };
    let ((), (reply, goodbye)) = tokio::join!(mdns.frame_goodbye(b"goodbye".to_vec()), taken);
    assert_eq!(reply, Some(Framed::Message(b"reply".to_vec())));
    assert_eq!(goodbye, Some(Framed::Goodbye(b"goodbye".to_vec())));

    // Nobody takes it, and then nobody is there to.
    mdns.frame(b"reply");
    let start = tokio::time::Instant::now();
    mdns.frame_goodbye(b"goodbye".to_vec()).await;
    assert_eq!(start.elapsed(), GOODBYE_WAIT);
    drop(framed);
    mdns.frame_goodbye(b"goodbye".to_vec()).await;
    assert_eq!(start.elapsed(), GOODBYE_WAIT);
}

#[tokio::test]
async fn a_responder_with_a_full_framed_queue_still_hands_over_its_goodbye() {
    let (tx, mut framed) = mpsc::channel(1);
    let mdns = loopback(tx);
    mdns.frame(&service().announcement());
    let (stop, stopped) = oneshot::channel();
    let (withdrawn, mut done) = oneshot::channel();
    let socket = UdpSocket::bind("[::1]:0").await.unwrap();
    let task = tokio::spawn(mdns.respond(socket, service(), stopped, withdrawn));
    stop.send(()).unwrap();
    // It isn't done while the goodbye has nowhere to go.
    let early = tokio::time::timeout(Duration::from_millis(50), &mut done).await;
    assert!(early.is_err(), "{early:?}");
    let reply = framed.recv().await.unwrap();
    assert_eq!(reply, Framed::Message(service().announcement()));
    let goodbye = tokio::time::timeout(Duration::from_secs(5), framed.recv()).await;
    let goodbye = goodbye.unwrap().unwrap();
    assert_eq!(goodbye, Framed::Goodbye(service().goodbye()));
    let _ = done.await.unwrap();
    task.await.unwrap();
}
