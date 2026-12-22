use super::*;
use crate::radio::brcm::iovar::fake::Fake;
use crate::radio::brcm::wire::SERVICE_PAYLOAD;
use crate::radio::types::MacAddr;

const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);
const PEER: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 1]);

fn with_a_peer_near() -> Fake {
    let firmware = Fake::default();
    firmware.with(|state| state.nearby = vec![(PEER, -50)]);
    firmware
}

/// Whether nothing registered or pinned is left.
fn undone(firmware: &Fake) -> bool {
    firmware.with(|state| state.registered.is_empty() && state.neighbours.is_empty())
}

async fn reads(firmware: &Fake, wanted: usize) {
    // The polls themselves run on blocking threads, outside the paused clock.
    while firmware.with(|state| state.gets) < wanted {
        tokio::task::yield_now().await;
    }
}

fn start(firmware: &Fake) -> (Poller, watch::Receiver<Vec<PeerInfo>>) {
    let (publish, peers) = watch::channel(Vec::new());
    let opened = firmware.clone();
    let open = || Ok(Peers::new(opened, OWN, true));
    (Poller::start(open, publish), peers)
}

#[tokio::test]
async fn the_poller_publishes_changes_and_stops_for_good() {
    let firmware = with_a_peer_near();
    let (poller, mut peers) = start(&firmware);
    peers.changed().await.unwrap();
    assert_eq!(peers.borrow_and_update()[0].mac, PEER);
    poller.advertise(vec![2, 1, 0, 9]);
    reads(&firmware, 3).await;
    assert!(firmware.with(|state| state.sets.iter().any(|(name, _)| name == "awdl_afs_pload")));
    poller.stop().await;
    assert!(undone(&firmware));
    let gets = firmware.with(|state| state.gets);
    tokio::time::pause();
    tokio::time::sleep(20 * POLL).await;
    assert_eq!(firmware.with(|state| state.gets), gets, "no timer is left");
}

#[tokio::test(start_paused = true)]
async fn a_receiver_that_left_is_withdrawn_on_a_later_poll() {
    let payloads = |firmware: &Fake| -> Vec<Vec<u8>> {
        let sets = firmware.with(|state| state.sets.clone());
        let ours = sets.into_iter().filter(|(name, _)| name == SERVICE_PAYLOAD);
        ours.map(|(_, data)| data).collect()
    };
    let firmware = Fake::default();
    let (poller, _peers) = start(&firmware);
    poller.advertise(vec![2, 1, 0, 9]);
    while payloads(&firmware).is_empty() {
        tokio::task::yield_now().await;
    }
    firmware.with(|state| state.unwritable = vec![SERVICE_PAYLOAD]);
    poller.advertise(Vec::new());
    while payloads(&firmware).len() < 3 {
        tokio::task::yield_now().await;
    }
    // The start reads once, and each pass once after its writes, so this is
    // the refused one's end.
    reads(&firmware, 3).await;
    firmware.with(|state| state.unwritable.clear());
    // Nothing more is asked of it: two more passes alone have to do this.
    while firmware.with(|state| state.gets) < 5 {
        tokio::time::sleep(POLL).await;
    }
    assert_eq!(payloads(&firmware)[1..], [vec![], vec![4, 0, 4, 0], vec![]]);
    poller.stop().await;
}

#[tokio::test]
async fn dropping_the_poller_or_its_reader_ends_the_polling() {
    for keep_poller in [false, true] {
        let firmware = with_a_peer_near();
        let (poller, mut peers) = start(&firmware);
        peers.changed().await.unwrap();
        let mut held = (Some(poller), Some(peers));
        if keep_poller {
            held.1 = None;
        } else {
            held.0 = None;
        }
        while !undone(&firmware) {
            tokio::task::yield_now().await;
        }
    }
}

#[tokio::test]
async fn firmware_that_cannot_be_opened_leaves_the_link_without_peers() {
    let (publish, peers) = watch::channel(Vec::new());
    let open = || Err::<Peers<Fake>, _>(io::Error::from_raw_os_error(libc::EPERM));
    Poller::start(open, publish).stop().await;
    assert!(peers.borrow().is_empty());
}
