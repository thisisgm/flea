use std::net::{SocketAddrV6, UdpSocket};

use super::*;

const LOOPBACK: u32 = 1;
const MAC: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 1]);
const OTHER: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 2]);

/// Changes the network of the namespace it runs in, so only in one of its
/// own: `unshare -rn cargo test -p flea-airdrop -- --ignored neighbour`.
#[test]
#[ignore = "needs a network namespace of its own"]
fn a_neighbour_is_claimed_only_where_there_is_none() {
    let mut route = Rtnl::open().unwrap();
    route.set_up(LOOPBACK, true).unwrap();
    let addr = MAC.link_local();
    let permanent = |route: &mut Rtnl| {
        let entry = route.neighbour(LOOPBACK, addr).unwrap();
        entry.is_some_and(|entry| u16_at(&entry, NDM_STATE) == NUD_PERMANENT)
    };
    assert!(route.neighbour_free(LOOPBACK, addr).unwrap());
    assert!(route.claim_neighbour(LOOPBACK, addr, MAC).unwrap());
    assert!(!route.neighbour_free(LOOPBACK, addr).unwrap());
    assert!(!route.claim_neighbour(LOOPBACK, addr, OTHER).unwrap());
    assert!(permanent(&mut route));
    // Ours by its mark and its peer, to a later process too.
    route.release_neighbour(LOOPBACK, addr, OTHER).unwrap();
    assert!(permanent(&mut route));
    let mut later = Rtnl::open().unwrap();
    later.release_neighbour(LOOPBACK, addr, MAC).unwrap();
    assert!(route.neighbour(LOOPBACK, addr).unwrap().is_none());
    route.release_neighbour(LOOPBACK, addr, MAC).unwrap();
    route.del_neighbour(LOOPBACK, addr).unwrap();
    route.del_neighbour(i32::MAX as u32, addr).unwrap();

    // The same entry, made by another program.
    let mut theirs = ndmsg(LOOPBACK, NUD_PERMANENT);
    let mut a = Attrs::new();
    a.bytes(NDA_DST, &addr.octets()).bytes(NDA_LLADDR, &MAC.0);
    theirs.extend_from_slice(&a.0);
    let flags = NLM_F_CREATE | NLM_F_EXCL;
    route.socket.request(RTM_NEWNEIGH, flags, &theirs).unwrap();
    route.release_neighbour(LOOPBACK, addr, MAC).unwrap();
    assert!(permanent(&mut route));
    route.del_neighbour(LOOPBACK, addr).unwrap();

    // What the kernel leaves of an address nobody answered at.
    let mut unresolved = ndmsg(LOOPBACK, NUD_FAILED);
    let mut a = Attrs::new();
    a.bytes(NDA_DST, &addr.octets());
    unresolved.extend_from_slice(&a.0);
    let made = route.socket.request(RTM_NEWNEIGH, flags, &unresolved);
    made.unwrap();
    assert!(route.claim_neighbour(LOOPBACK, addr, MAC).unwrap());
    assert!(permanent(&mut route));
    route.release_neighbour(LOOPBACK, addr, MAC).unwrap();
    assert!(route.neighbour_free(LOOPBACK, addr).unwrap());
}

/// The state, flags, MAC, maker's mark and extended flags of the neighbour at
/// `addr`: all another program can have set.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    state: u16,
    flags: u8,
    mac: Option<Vec<u8>>,
    mark: Option<Vec<u8>>,
    extended: Option<Vec<u8>>,
}

fn seen(route: &mut Rtnl, index: u32, addr: Ipv6Addr) -> Option<Seen> {
    let entry = route.neighbour(index, addr).unwrap()?;
    let attribute = |kind| attr(&entry[NDMSG..], kind).map(<[u8]>::to_vec);
    Some(Seen {
        state: state(&entry),
        flags: entry[NDM_FLAGS],
        mac: attribute(NDA_LLADDR),
        mark: attribute(NDA_PROTOCOL),
        extended: attribute(NDA_FLAGS_EXT),
    })
}

const NDA_FLAGS_EXT: u16 = 15;
const NTF_EXT_LEARNED: u8 = 0x10;
/// `NTF_EXT_MANAGED`, in `NDA_FLAGS_EXT`.
const MANAGED: u32 = 1;
const THEIR_MARK: u8 = 77;
const NUD_REACHABLE: u16 = 0x02;

fn ip(args: &str) {
    let mut command = std::process::Command::new("ip");
    assert!(command.args(args.split(' ')).status().unwrap().success());
}

/// Makes a link of the test's own, as they run side by side in one namespace,
/// and gives this end an address. Nobody at the other end answers.
fn link(route: &mut Rtnl, name: &str) -> u32 {
    let peer = format!("{name}p");
    ip(&format!("link add {name} type veth peer name {peer}"));
    ip(&format!("link set {name} addrgenmode none"));
    ip(&format!("link set {peer} addrgenmode none up"));
    ip(&format!("link set {name} up"));
    // /sys can be another namespace's, whose interfaces it then lists.
    let shown = std::process::Command::new("ip")
        .args(["-o", "link", "show", name])
        .output()
        .unwrap();
    let shown = String::from_utf8(shown.stdout).unwrap();
    let index = shown.split(':').next().unwrap().parse().unwrap();
    let ours = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 0xee]);
    route
        .add_link_local_nodad(index, ours.link_local())
        .unwrap();
    index
}

/// Another program puts its neighbour in, in place of any other.
fn put(other: &mut Rtnl, index: u32, at: MacAddr, wanted: &Seen) -> Seen {
    let addr = at.link_local();
    let mut request = |state, extended: Option<u32>| {
        let mut message = ndmsg(index, state);
        message[NDM_FLAGS] = wanted.flags;
        let mut a = Attrs::new();
        a.bytes(NDA_DST, &addr.octets());
        a.bytes(NDA_LLADDR, wanted.mac.as_ref().unwrap());
        a.bytes(NDA_PROTOCOL, wanted.mark.as_ref().unwrap());
        if let Some(extended) = extended {
            a.u32(NDA_FLAGS_EXT, extended);
        }
        message.extend_from_slice(&a.0);
        let flags = NLM_F_CREATE | NLM_F_REPLACE;
        other.socket.request(RTM_NEWNEIGH, flags, &message).unwrap();
    };
    request(wanted.state, None);
    if wanted.extended.is_some() {
        // The kernel takes this flag alone, for an entry that has its address.
        request(wanted.state, Some(MANAGED));
    }
    let theirs = seen(other, index, addr).unwrap();
    assert_eq!(&theirs, wanted, "as it was put");
    theirs
}

/// Another program's entry for `MAC`, which the kernel checks.
fn learned(flags: u8) -> Seen {
    Seen {
        state: NUD_REACHABLE,
        flags,
        mac: Some(MAC.0.to_vec()),
        mark: Some(vec![THEIR_MARK]),
        extended: None,
    }
}

/// An entry nobody answered for, or one nobody answers for any more.
fn put_failed(route: &mut Rtnl, index: u32, addr: Ipv6Addr) {
    let mut failed = ndmsg(index, NUD_FAILED);
    let mut a = Attrs::new();
    a.bytes(NDA_DST, &addr.octets());
    failed.extend_from_slice(&a.0);
    let flags = NLM_F_CREATE;
    route.socket.request(RTM_NEWNEIGH, flags, &failed).unwrap();
}

/// The entry an offer looked at before another program put its own in.
fn looked(index: u32, state: u16, flags: u8) -> Vec<u8> {
    let mut entry = ndmsg(index, state);
    entry[NDM_FLAGS] = flags;
    entry
}

/// What an offer for `MAC` can do to another program's entry, whatever was
/// there when it looked: gives `check` the entry before and after.
fn offers(route: &mut Rtnl, index: u32, wanted: &Seen, check: impl Fn(&Seen, Seen, &str)) {
    let mut other = Rtnl::open().unwrap();
    let addr = MAC.link_local();
    let theirs = put(&mut other, index, MAC, wanted);
    let now = |route: &mut Rtnl| seen(route, index, addr).unwrap();
    route.offer_neighbour(index, addr, MAC).unwrap();
    check(&theirs, now(route), "it was there before");
    route.create_neighbour(index, addr, MAC).unwrap();
    check(&theirs, now(route), "there was none");
    for state in [NUD_INCOMPLETE, NUD_FAILED] {
        for flags in [0, NTF_ROUTER] {
            route.del_neighbour(index, addr).unwrap();
            let mut listener = Listener::open(index, addr).unwrap();
            let theirs = put(&mut other, index, MAC, wanted);
            resolve_neighbour(&mut listener, MAC, &looked(index, state, flags)).unwrap();
            // An answer comes in like any other packet.
            std::thread::sleep(std::time::Duration::from_millis(10));
            check(&theirs, now(route), "nobody had answered for it");
        }
    }
    route.del_neighbour(index, addr).unwrap();
}

/// Another program puts its neighbour in at any point between what is read and
/// what is done about it, over a socket of its own.
#[test]
#[ignore = "needs a network namespace of its own, and ip"]
fn a_shared_neighbour_is_offered_and_never_changes_another_programs() {
    let mut route = Rtnl::open().unwrap();
    let index = link(&mut route, "fleaa");
    let addr = MAC.link_local();
    for _ in 0..2 {
        route.offer_neighbour(index, addr, MAC).unwrap();
        let ours = seen(&mut route, index, addr).unwrap();
        assert_eq!((ours.state, ours.mark), (NUD_NOARP, None));
        assert_eq!(ours.mac.as_deref(), Some(&MAC.0[..]));
    }
    route.del_neighbour(index, addr).unwrap();

    for mac in [MAC, OTHER] {
        for (state, flags, managed) in [
            (NUD_PERMANENT, 0, false),
            (NUD_PERMANENT, NTF_EXT_LEARNED, false),
            (NUD_NOARP, 0, false),
            (NUD_NOARP, NTF_EXT_LEARNED, false),
            (NUD_NOARP, 0, true),
            (NUD_NOARP, NTF_EXT_LEARNED, true),
            (NUD_PERMANENT, NTF_ROUTER, false),
            (NUD_NOARP, NTF_ROUTER, false),
        ] {
            let wanted = Seen {
                state,
                flags,
                mac: Some(mac.0.to_vec()),
                mark: Some(vec![THEIR_MARK]),
                extended: managed.then(|| MANAGED.to_ne_bytes().to_vec()),
            };
            offers(&mut route, index, &wanted, |theirs, now, when| {
                assert_eq!(&now, theirs, "{when}");
            });
        }
    }
    // One that went again since it was read is made on the next read.
    let mut listener = Listener::open(index, addr).unwrap();
    resolve_neighbour(&mut listener, MAC, &looked(index, NUD_INCOMPLETE, 0)).unwrap();
    assert_eq!(seen(&mut route, index, addr), None);
}

/// One the kernel keeps up to date for another program by itself. Hearing of
/// another MAC only has the kernel check the one it has.
#[test]
#[ignore = "needs a network namespace of its own, and ip"]
fn another_programs_learned_neighbour_keeps_its_mac_and_flags() {
    let mut route = Rtnl::open().unwrap();
    let mut other = Rtnl::open().unwrap();
    let index = link(&mut route, "fleab");
    let addr = MAC.link_local();
    for mac in [MAC, OTHER] {
        for (flags, managed) in [
            (NTF_EXT_LEARNED, false),
            (0, true),
            (0, false),
            (NTF_ROUTER, false),
            (NTF_ROUTER | NTF_EXT_LEARNED, false),
        ] {
            let wanted = Seen {
                state: NUD_REACHABLE,
                flags,
                mac: Some(mac.0.to_vec()),
                mark: Some(vec![THEIR_MARK]),
                extended: managed.then(|| MANAGED.to_ne_bytes().to_vec()),
            };
            offers(&mut route, index, &wanted, |theirs, mut now, when| {
                assert!(now.state & NUD_CHECKED != 0, "{when}: {now:?}");
                if mac == OTHER {
                    now.state = theirs.state;
                }
                assert_eq!(&now, theirs, "{when}");
            });
        }
    }
    // One of theirs that nobody answered for is answered, and stays theirs.
    put_failed(&mut other, index, addr);
    let mut managed = ndmsg(index, 0);
    let mut a = Attrs::new();
    a.bytes(NDA_DST, &addr.octets())
        .u8(NDA_PROTOCOL, THEIR_MARK)
        .u32(NDA_FLAGS_EXT, MANAGED);
    managed.extend_from_slice(&a.0);
    other.socket.request(RTM_NEWNEIGH, 0, &managed).unwrap();
    route.offer_neighbour(index, addr, MAC).unwrap();
    let now = seen(&mut route, index, addr).unwrap();
    assert!(now.state & NUD_CHECKED != 0, "{now:?}");
    assert_eq!(now.mac.as_deref(), Some(&MAC.0[..]));
    assert_eq!(now.extended, Some(MANAGED.to_ne_bytes().to_vec()));
    assert_eq!(now.mark, Some(vec![THEIR_MARK]));
    route.del_neighbour(index, addr).unwrap();
    // So is a router's, which stays one.
    let router = learned(NTF_ROUTER);
    put(&mut other, index, MAC, &router);
    put_failed(&mut other, index, addr);
    assert!(route.neighbour_free(index, addr).unwrap());
    route.offer_neighbour(index, addr, MAC).unwrap();
    let mut now = seen(&mut route, index, addr).unwrap();
    assert!(now.state & NUD_CHECKED != 0, "{now:?}");
    now.state = router.state;
    assert_eq!(now, router);
}

/// An entry that fails keeps its router flag, without a MAC to know it by.
#[test]
#[ignore = "needs a network namespace of its own, and ip"]
fn a_neighbour_that_failed_since_it_was_read_keeps_its_flag() {
    let mut route = Rtnl::open().unwrap();
    let mut other = Rtnl::open().unwrap();
    let index = link(&mut route, "flead");
    let addr = MAC.link_local();
    for (before, after) in [(0, NTF_ROUTER), (NTF_ROUTER, 0)] {
        put(&mut other, index, MAC, &learned(before));
        put_failed(&mut other, index, addr);
        let mut listener = Listener::open(index, addr).unwrap();
        let read = route.neighbour(index, addr).unwrap().unwrap();
        assert!(unresolved(&read) && read[NDM_FLAGS] == before);
        put(&mut other, index, MAC, &learned(after));
        put_failed(&mut other, index, addr);
        let failed = seen(&mut route, index, addr).unwrap();
        assert_eq!((failed.flags, failed.mac), (after, None));
        resolve_neighbour(&mut listener, MAC, &read).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let mut now = seen(&mut route, index, addr).unwrap();
        assert!(now.state & NUD_CHECKED != 0, "{now:?}");
        now.state = NUD_REACHABLE;
        assert_eq!(now, learned(after));
    }
}

/// A datagram goes to an offered neighbour with nothing asked first, and one
/// that already waited for an answer goes once the neighbour is offered, which
/// then lasts for as long as it's offered again.
#[test]
#[ignore = "needs a network namespace of its own, and ip"]
fn an_offered_neighbour_is_sent_to_without_discovery() {
    use std::io::Read;
    use std::time::{Duration, Instant};

    const ETHERTYPE: u16 = 0x86dd;
    const UDP: u8 = 17;
    let mut route = Rtnl::open().unwrap();
    let index = link(&mut route, "fleac");
    // The kernel checks sooner with this, and the test takes longer without.
    let _ = std::fs::write("/proc/sys/net/ipv6/neigh/fleac/delay_first_probe_time", "1");

    let protocol = socket2::Protocol::from(i32::from(ETHERTYPE.to_be()));
    let kind = socket2::Type::RAW;
    let wire = socket2::Socket::new(socket2::Domain::PACKET, kind, Some(protocol)).unwrap();
    wire.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // The next frame to `mac`, by its protocol. The other tests' are to others.
    let next = |mac: MacAddr| {
        let mut frame = [0; 2048];
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let length = (&wire).read(&mut frame).unwrap();
            if length > 20 && frame[..6] == mac.0 {
                return frame[20];
            }
        }
        panic!("nothing was sent to {mac}");
    };
    let socket = UdpSocket::bind("[::]:0").unwrap();
    let send = |mac: MacAddr| {
        let to = SocketAddrV6::new(mac.link_local(), 9, 0, index);
        socket.send_to(b"flea", to).unwrap();
    };
    let new = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 5]);
    route.offer_neighbour(index, new.link_local(), new).unwrap();
    send(new);
    assert_eq!(next(new), UDP);
    for (last, gave_up) in [(6, false), (7, true)] {
        let late = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, last]);
        let addr = late.link_local();
        if gave_up {
            put_failed(&mut route, index, addr);
        } else {
            send(late);
        }
        let entry = route.neighbour(index, addr).unwrap().unwrap();
        assert!(unresolved(&entry));
        route.offer_neighbour(index, addr, late).unwrap();
        assert_eq!(next(late), UDP);
    }
    // Nobody answers the kernel's own checks, so without the offers it fails.
    let late = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 6]);
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        send(late);
        route
            .offer_neighbour(index, late.link_local(), late)
            .unwrap();
        let entry = route.neighbour(index, late.link_local()).unwrap().unwrap();
        assert!(!unresolved(&entry));
        if state(&entry) == NUD_REACHABLE {
            break;
        }
        assert!(Instant::now() < deadline, "{}", state(&entry));
        std::thread::sleep(Duration::from_millis(300));
    }
}
