use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio::sync::Semaphore;
use tokio::time::{sleep, sleep_until, timeout, timeout_at};

use super::*;

const LOCAL: &str = "[fe80::1%7]:8770";

fn local() -> SocketAddrV6 {
    LOCAL.parse().unwrap()
}

fn mac() -> MacAddr {
    "86:08:04:8a:2b:f4".parse().unwrap()
}

fn found(instance: &str, mac: MacAddr) -> Found {
    Found {
        instance: instance.into(),
        host: "mac".into(),
        port: 8771,
        addr: mac.link_local(),
        flags: 0,
    }
}

async fn answers(model: &str) -> Option<Receiver> {
    Some(Receiver {
        computer_name: "A Mac".into(),
        model_name: Some(model.into()),
        record: None,
    })
}

async fn silence() -> Option<Receiver> {
    None
}

/// mDNS names a service, and it's asked if there is room.
fn named<F>(probes: &mut Probes, found: Found, local: SocketAddrV6, ask: impl Fn(SocketAddrV6) -> F)
where
    F: Future<Output = Option<Receiver>> + Send + 'static,
{
    probes.found(found, local);
    probes.start(ask);
}

#[tokio::test(start_paused = true)]
async fn a_mac_open_to_everyone_is_listed_from_the_radios_table_alone() {
    let mut probes = Probes::new(true);
    probes.near(&[mac()], local(), |_| answers("MacBookPro18,1"));
    let probe = probes.ended().await.unwrap();
    assert_eq!(
        probes.settle(&probe).unwrap().line(Some(-48)),
        json!({
            "event":"peer", "id":"86:08:04:8a:2b:f4", "rssi":-48, "service_id":null,
            "name":"A Mac", "model":"MacBookPro18,1",
            "address":"[fe80::8408:4ff:fe8a:2bf4%7]:8770", "phone":false,
        })
    );
    sleep(Duration::from_secs(60)).await;
    probes.near(&[mac()], local(), |_| silence());
    assert!(probes.ended().await.is_none(), "asked once");
}

#[tokio::test(start_paused = true)]
async fn a_peer_mdns_named_keeps_its_id_and_port_and_is_not_asked_twice() {
    let mut probes = Probes::new(true);
    named(&mut probes, found("abcd", mac()), local(), |_| {
        answers("iPhone17,1")
    });
    named(&mut probes, found("abcd", mac()), local(), |_| silence());
    probes.near(&[mac()], local(), |_| silence());
    assert_eq!(probes.room(), LIMIT - 1, "one probe is out");
    let probe = probes.ended().await.unwrap();
    let line = probes.settle(&probe).unwrap().line(None);
    assert_eq!(line["id"], "86:08:04:8a:2b:f4");
    assert_eq!(line["service_id"], "abcd");
    assert_eq!(line["address"], "[fe80::8408:4ff:fe8a:2bf4%7]:8771");
    assert_eq!(line["phone"], true);
    probes.near(&[mac()], local(), |_| silence());
    assert!(probes.ended().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_peer_silent_or_withdrawn_is_not_listed_but_can_be_asked_again() {
    for withdrawn in [false, true] {
        let mut probes = Probes::new(true);
        if withdrawn {
            named(&mut probes, found("abcd", mac()), local(), |_| {
                answers("iPhone17,1")
            });
            probes.lost("abcd");
        } else {
            named(&mut probes, found("abcd", mac()), local(), |_| silence());
        }
        let probe = probes.ended().await.unwrap();
        assert!(probes.settle(&probe).is_none());
        assert!(probes.seen.is_empty());
        sleep(Duration::from_secs(60)).await;
        probes.near(&[mac()], local(), |_| answers("iPhone17,1"));
        let probe = probes.ended().await.unwrap();
        assert!(probes.settle(&probe).is_some());
    }
}

#[tokio::test(start_paused = true)]
async fn our_own_address_is_never_asked() {
    let own = SocketAddrV6::new(mac().link_local(), 8770, 0, 7);
    let mut probes = Probes::new(true);
    probes.near(&[mac()], own, |_| silence());
    named(&mut probes, found("abcd", mac()), own, |_| silence());
    assert_eq!(probes.room(), LIMIT);
}

/// Every look finds eight other peers, and mDNS names two more, while each
/// answer takes longer than the time between looks.
#[tokio::test(start_paused = true)]
async fn rotating_peers_never_have_more_than_eight_probes_out() {
    let (out, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let ask = |_| {
        let (out, peak) = (out.clone(), peak.clone());
        async move {
            peak.fetch_max(out.fetch_add(1, SeqCst) + 1, SeqCst);
            sleep(Duration::from_secs(5)).await;
            out.fetch_sub(1, SeqCst);
            None
        }
    };
    let peer = |look: u8, i: u8| MacAddr([2, 0x11, 0x22, 0x33, look, i]);
    let mut probes = Probes::new(true);
    let mut asked = 0;
    for look in 0..20 {
        for i in 8..10 {
            if probes.room() > 0 {
                let service = found(&format!("{look}-{i}"), peer(look, i));
                named(&mut probes, service, local(), ask);
            }
        }
        let near: Vec<_> = (0..8).map(|i| peer(look, i)).collect();
        probes.near(&near, local(), ask);
        assert_eq!(probes.room(), 0);
        let next = Instant::now() + Duration::from_secs(2);
        while let Ok(Some(probe)) = timeout_at(next, probes.ended()).await {
            assert!(probes.settle(&probe).is_none());
            asked += 1;
        }
        sleep_until(next).await;
    }
    assert_eq!(peak.load(SeqCst), LIMIT);
    assert!(asked >= 5 * LIMIT, "the slots come free again: {asked}");
    while let Some(probe) = probes.ended().await {
        probes.settle(&probe);
    }
    probes.near(&[], local(), ask);
    assert_eq!(probes.direct.unwrap().known(), 0, "nobody is left behind");
}

#[tokio::test(start_paused = true)]
async fn a_userspace_browse_keeps_no_direct_peers() {
    let mut probes = Probes::new(false);
    for i in 0..100 {
        let peer = MacAddr([2, 0x11, 0x22, 0x33, 0x44, i]);
        named(&mut probes, found("abcd", peer), local(), |_| {
            answers("iPhone17,1")
        });
        let probe = probes.ended().await.unwrap();
        assert!(probes.settle(&probe).is_some());
        probes.lost("abcd");
        probes.near(&[peer], local(), |_| silence());
    }
    assert!(probes.direct.is_none() && probes.seen.is_empty());
    assert_eq!(probes.room(), LIMIT);
}

fn numbered(i: u8) -> Found {
    found(&i.to_string(), MacAddr([2, 0x11, 0x22, 0x33, 0x44, i]))
}

/// A browse as `browse_on` runs one, with a gate on every answer.
struct Gated {
    probes: Probes,
    say: mpsc::Sender<BrowseEvent>,
    events: mpsc::Receiver<BrowseEvent>,
    /// Everyone asked, each held until its gate opens.
    gates: Arc<Mutex<HashMap<SocketAddrV6, Arc<Semaphore>>>>,
    peak: usize,
}

impl Gated {
    /// Services 0 to 8 are named, which is one more than can be asked.
    async fn full(native: bool) -> Self {
        let (say, events) = mpsc::channel(64);
        let mut browse = Gated {
            probes: Probes::new(native),
            say,
            events,
            gates: Arc::default(),
            peak: 0,
        };
        for i in 0..=LIMIT as u8 {
            browse.says(BrowseEvent::Found(numbered(i))).await;
        }
        assert_eq!(browse.turn(async || {}).await, None);
        assert_eq!(browse.asked(), LIMIT);
        browse
    }

    async fn says(&self, event: BrowseEvent) {
        self.say.send(event).await.unwrap();
    }

    fn asked(&self) -> usize {
        self.gates.lock().unwrap().len()
    }

    fn was_asked(&self, found: &Found) -> bool {
        let address = endpoint(found, local()).unwrap();
        self.gates.lock().unwrap().contains_key(&address)
    }

    fn answer(&self, found: &Found) {
        let address = endpoint(found, local()).unwrap();
        self.gates.lock().unwrap()[&address].add_permits(1);
    }

    /// Runs until a probe ends, or for a while if none does, and gives the
    /// service listed. `meanwhile` happens while its signal is looked up.
    async fn turn(&mut self, meanwhile: impl AsyncFnOnce()) -> Option<String> {
        let gates = self.gates.clone();
        let ask = move |address| {
            let gate = Arc::new(Semaphore::new(0));
            gates.lock().unwrap().insert(address, gate.clone());
            async move {
                gate.acquire().await.unwrap().forget();
                answers("iPhone17,1").await
            }
        };
        let next = self.probes.next(&mut self.events, local(), ask);
        let probe = timeout(Duration::from_secs(1), next).await;
        self.peak = self.peak.max(self.probes.out.len());
        let rssi = async |_| {
            meanwhile().await;
            None
        };
        let probe = probe.ok()?.expect("the browser runs");
        let events = &mut self.events;
        let line = self.probes.line(&probe, events, local(), rssi).await?;
        Some(line["service_id"].as_str().unwrap().into())
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_withdrawn_while_every_probe_is_out_is_never_listed() {
    for native in [false, true] {
        let mut browse = Gated::full(native).await;
        browse.says(BrowseEvent::Lost("0".into())).await;
        browse.answer(&numbered(0));
        assert_eq!(browse.turn(async || {}).await, None);
        // Its place goes to the one that waited, and the rest still list.
        browse.answer(&numbered(1));
        assert_eq!(browse.turn(async || {}).await.as_deref(), Some("1"));
        browse.answer(&numbered(8));
        assert_eq!(browse.turn(async || {}).await.as_deref(), Some("8"));
        assert_eq!(browse.peak, LIMIT);
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_withdrawn_while_its_signal_is_looked_up_is_not_listed() {
    let mut browse = Gated::full(true).await;
    browse.answer(&numbered(0));
    let say = browse.say.clone();
    let withdraw = async || say.send(BrowseEvent::Lost("0".into())).await.unwrap();
    assert_eq!(browse.turn(withdraw).await, None);
    assert!(!browse.probes.seen.contains_key("0"));
}

#[tokio::test(start_paused = true)]
async fn a_service_that_moved_while_every_probe_is_out_is_listed_where_it_is() {
    let mut browse = Gated::full(true).await;
    let moved = Found {
        port: 9000,
        ..numbered(0)
    };
    browse.says(BrowseEvent::Found(moved.clone())).await;
    browse.answer(&numbered(0));
    assert_eq!(browse.turn(async || {}).await, None, "the old address");
    // The one that waited longest has the place, then the new address.
    assert_eq!(browse.turn(async || {}).await, None);
    assert!(browse.was_asked(&numbered(8)) && !browse.was_asked(&moved));
    browse.answer(&numbered(8));
    assert_eq!(browse.turn(async || {}).await.as_deref(), Some("8"));
    assert_eq!(browse.turn(async || {}).await, None);
    browse.answer(&moved);
    assert_eq!(browse.turn(async || {}).await.as_deref(), Some("0"));
    assert_eq!(browse.peak, LIMIT);
}

#[tokio::test(start_paused = true)]
async fn what_waits_is_bounded_by_what_is_named_and_a_withdrawn_one_is_not_asked() {
    let mut browse = Gated::full(true).await;
    for port in 9000..9500 {
        let moved = Found {
            port,
            ..numbered(8)
        };
        browse.says(BrowseEvent::Found(moved)).await;
        if port % 50 == 0 {
            assert_eq!(browse.turn(async || {}).await, None);
            assert_eq!(browse.probes.waiting.len(), 1);
        }
    }
    browse.says(BrowseEvent::Lost("8".into())).await;
    assert_eq!(browse.turn(async || {}).await, None);
    assert!(browse.probes.waiting.is_empty());
    browse.answer(&numbered(0));
    assert_eq!(browse.turn(async || {}).await.as_deref(), Some("0"));
    assert_eq!(browse.turn(async || {}).await, None);
    assert_eq!(browse.asked(), LIMIT, "nobody else was asked");
    assert_eq!(browse.probes.room(), 1);
}
