use std::cell::RefCell;
use std::collections::VecDeque;

use tokio::time::Instant;

use super::*;
use crate::proto::mdns::{Service, RECEIVER_FLAGS};
use crate::radio::announce::{validate, Content};

const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);

#[derive(Default)]
struct Recorder {
    frames: RefCell<Vec<(Instant, Vec<u8>)>>,
    replies: RefCell<VecDeque<Sent>>,
}

impl Air for &Recorder {
    async fn send(&self, frame: Vec<u8>) -> Sent {
        self.frames.borrow_mut().push((Instant::now(), frame));
        self.replies.borrow_mut().pop_front().unwrap_or(Sent::Yes)
    }
}

impl Recorder {
    fn contents(&self) -> Vec<Content> {
        let frames = self.frames.borrow();
        frames
            .iter()
            .map(|(_, frame)| {
                validate(frame, OWN, OWN.link_local()).expect("a daemon-worthy frame")
            })
            .collect()
    }
}

fn service() -> Service {
    Service {
        instance: "abcd12340000".into(),
        host: "flea-abcd12340000".into(),
        port: 8770,
        addr: OWN.link_local(),
        flags: RECEIVER_FLAGS,
    }
}

fn relay(
    air: Option<&Recorder>,
    announcement: Option<Vec<u8>>,
) -> (Option<Messages>, Relay<&Recorder>) {
    Relay::new(air, OWN, OWN.link_local(), announcement)
}

#[tokio::test(start_paused = true)]
async fn an_announcement_repeats_every_three_seconds_and_stops_with_the_relay() {
    let air = Recorder::default();
    let (_tx, mut relay) = relay(Some(&air), Some(service().announcement()));
    assert!(timeout(Duration::from_secs(7), relay.run()).await.is_err());
    let contents = air.contents();
    assert_eq!(contents.len(), 3);
    assert!(matches!(contents[0], Content::Announcement(_)));
    drop(relay);
    sleep(Duration::from_secs(60)).await;
    assert_eq!(air.frames.borrow().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn queued_messages_keep_the_daemons_spacing_and_retry_when_busy() {
    let air = Recorder::default();
    air.replies.borrow_mut().extend([Sent::Yes, Sent::Busy]);
    let (tx, mut relay) = relay(Some(&air), None);
    let tx = tx.unwrap();
    tx.try_send(Framed::Message(service().announcement()))
        .unwrap();
    tx.try_send(Framed::Goodbye(service().goodbye())).unwrap();
    assert!(timeout(Duration::from_secs(1), relay.run()).await.is_err());
    assert_eq!(air.contents()[1..], [Content::Goodbye, Content::Goodbye]);
    let frames = air.frames.borrow();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[1].1, frames[2].1, "the same frame goes again");
    for pair in frames.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= Duration::from_millis(50));
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_queue_of_replies_makes_way_for_the_goodbye_at_the_end() {
    // Another program can hold the daemon's limit meanwhile.
    for busy in [0, TRIES - 1] {
        let air = Recorder::default();
        air.replies.borrow_mut().extend(vec![Sent::Busy; busy]);
        let (tx, mut relay) = relay(Some(&air), Some(service().announcement()));
        let tx = tx.unwrap();
        while tx
            .try_send(Framed::Message(service().announcement()))
            .is_ok()
        {}
        let start = Instant::now();
        let withdraw = async {
            tx.send(Framed::Goodbye(service().goodbye())).await.unwrap();
            // The engine keeps its end for a while after.
            sleep(SPACING).await;
        };
        relay.finish(withdraw).await;
        assert_eq!(air.contents(), vec![Content::Goodbye; busy + 1]);
        assert!(start.elapsed() < END);
    }
}

#[tokio::test(start_paused = true)]
async fn the_end_does_not_wait_for_ever_for_a_goodbye() {
    let air = Recorder::default();
    let (tx, mut stuck) = relay(Some(&air), None);
    let start = Instant::now();
    stuck.finish(std::future::pending::<()>()).await;
    assert_eq!(start.elapsed(), END);
    // With the engine gone there is none to wait for.
    drop(tx);
    stuck.finish(async {}).await;
    assert_eq!(start.elapsed(), END);
    assert!(air.frames.borrow().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_ended_lease_or_another_radio_sends_nothing_more() {
    let air = Recorder::default();
    air.replies.borrow_mut().push_back(Sent::Ended);
    let (_tx, mut ended) = relay(Some(&air), Some(service().announcement()));
    assert!(timeout(Duration::from_secs(60), ended.run()).await.is_err());
    assert_eq!(air.frames.borrow().len(), 1);

    let (tx, mut other) = relay(None, Some(service().announcement()));
    assert!(tx.is_none(), "plain multicast works there");
    assert!(timeout(Duration::from_secs(60), other.run()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_message_too_long_for_a_frame_is_dropped() {
    let air = Recorder::default();
    let (tx, mut relay) = relay(Some(&air), None);
    let tx = tx.unwrap();
    tx.try_send(Framed::Message(vec![0; announce::MAX_FRAME]))
        .unwrap();
    tx.try_send(Framed::Goodbye(service().goodbye())).unwrap();
    assert!(timeout(Duration::from_secs(1), relay.run()).await.is_err());
    assert_eq!(air.contents(), [Content::Goodbye]);
}
