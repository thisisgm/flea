//! [`Node`]: an AWDL node as a state machine driven by explicit time.
//!
//! It runs what legacy's daemon ran on its event loop: a
//! PSF every 110 TU and a MIF in the middle of every slot, the peer table
//! swept and the election run every second, the channel sequence derived
//! from the sync master's, and data sent only in the slots a peer shares
//! with us, clear of the slot edges. Beyond legacy it holds a peer's TCP SYN
//! until the peer is valid, and sends each valid peer an ICMPv6 echo now
//! and then.

use std::collections::{BTreeMap, VecDeque};
use std::string::String;
use std::vec::Vec;

use crate::awdl::channel::{Channel, Sequence};
use crate::awdl::election::{Election, Ranking};
use crate::awdl::frame::{self, Frame, Received};
use crate::awdl::ip::Ipv6Packet;
use crate::awdl::peer::{Peer, PeerInfo};
use crate::awdl::rate::TxRate;
use crate::awdl::sync::{Clock, MULTICAST_GUARD_US, SLOT_US, UNICAST_GUARD_US};
use crate::awdl::tlv::{self, Advert, HtCapabilities, Own};
use crate::awdl::{MacAddr, Time, TU};

/// What a node is given.
#[derive(Debug)]
pub enum Input<'a> {
    /// A frame the radio received at `rx_time`, from its 802.11 MAC header
    /// on, without FCS, with its signal strength if the radio reports it.
    Frame {
        rx_time: Time,
        rssi: Option<i8>,
        bytes: &'a [u8],
    },
    /// The timer the node last asked for expired; or just the time now.
    Timer(Time),
    /// A packet the IP stack wants sent.
    Outbound { now: Time, packet: Ipv6Packet },
}

/// What a node asks of its host, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Send `frame` now. `at` is the time the node decided to, from the
    /// input it was handling.
    Transmit { at: Time, frame: Frame },
    /// Call back with [`Input::Timer`] at this time, replacing any timer
    /// asked for before. Every input's actions end with one.
    ArmTimer(Time),
    /// A peer turned valid: give it a neighbour entry (NET-2), before the
    /// packets that follow.
    PeerUp(PeerInfo),
    /// A valid peer went quiet and was dropped.
    PeerDown(MacAddr),
    /// Hand this packet to the IP stack.
    Deliver(Ipv6Packet),
}

/// How a radio is present on AWDL: the one channel it stays on, and how.
/// Neither presence hops; a
/// radio that does would bring a third.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioConstraints {
    pub channel: Channel,
    pub presence: Presence,
}

/// How the radio's channel relates to the slots it advertises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// The radio stays on `channel`, which it shares with something else
    /// (an AP), and advertises the master's slots on it and no others
    /// (AWDL-12). It ranks masters by counter first, as legacy did in shared
    /// mode.
    Share,
    /// The radio stays on `channel` and has it to itself: it advertises it
    /// in every slot (AWDL-12), sends multicast in any slot and unicast in
    /// every slot a peer is there. It ranks masters by metric first, as Apple
    /// devices do (AWDL-9), so it can impose its schedule.
    Fixed,
}

impl Presence {
    /// How a radio present this way ranks masters.
    pub const fn ranking(self) -> Ranking {
        match self {
            Presence::Share => Ranking::CounterFirst,
            Presence::Fixed => Ranking::MetricFirst,
        }
    }
}

/// A node's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The AWDL address (AWDL-2).
    pub addr: MacAddr,
    /// The host name for the ARPA TLV.
    pub name: String,
    pub radio: RadioConstraints,
    /// The data rate towards peers that receive it (see [`TxRate::for_peer`]).
    pub rate: TxRate,
    /// Accept a peer's Block Ack session (AWDL-15).
    pub accept_addba: bool,
    /// The largest frame the radio takes, MAC header included.
    pub max_frame: usize,
    /// Peers heard more weakly than this, in dBm, aren't taken on; known
    /// ones are kept down to 5 dB below. `None` takes any.
    pub rssi_threshold: Option<i8>,
    /// Send each valid peer an ICMPv6 echo every few seconds.
    pub neighbour_echo: bool,
    /// Most peers tracked: [`MAX_PEERS`] by default.
    pub max_peers: usize,
    pub transmit: TransmitSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransmitSettings {
    /// Send unicast data once, without waiting for an ACK. On by default
    /// for [`Presence::Fixed`], as legacy sent on every fixed radio (patch
    /// `owl-05`): a peer visits our channel for a slot or two, and a frame
    /// the hardware retries past the visit (15 times over 75-140 ms on an
    /// AX201) holds up every frame behind it. Lost, it costs a TCP
    /// retransmission instead.
    pub no_ack: bool,
    /// Send unicast packets to one peer as A-MSDUs, up to the peer's limit.
    pub amsdu: bool,
    /// Send each broadcast or multicast frame as one unicast copy per peer,
    /// for radios whose firmware never sends group frames from an ad-hoc
    /// cell and resets when its queue stalls (Intel 8265).
    pub unicast_groups: bool,
}

impl Config {
    /// Legacy's defaults.
    pub fn new(addr: MacAddr, name: &str, radio: RadioConstraints) -> Config {
        let no_ack = radio.presence == Presence::Fixed;
        Config {
            addr,
            name: name.into(),
            radio,
            rate: TxRate::BASIC,
            accept_addba: false,
            max_frame: 2304,
            rssi_threshold: Some(-65),
            neighbour_echo: true,
            max_peers: MAX_PEERS,
            transmit: TransmitSettings {
                no_ack,
                amsdu: false,
                unicast_groups: false,
            },
        }
    }
}

/// Counters, for diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub rx_action: u64,
    pub rx_data: u64,
    pub rx_malformed: u64,
    pub tx_action: u64,
    pub tx_unicast: u64,
    pub tx_multicast: u64,
    pub tx_amsdu: u64,
    pub delivered: u64,
    pub dropped_no_peer: u64,
    pub dropped_queue_full: u64,
    pub dropped_expired: u64,
    pub syn_held: u64,
    pub syn_released: u64,
    pub no_overlap: u64,
    pub peers_evicted: u64,
}

/// Announced in the Version TLV: macOS, as legacy announced.
const DEVCLASS: u8 = tlv::devclass::MACOS;
/// What the HT Capabilities TLV announces.
const HT: HtCapabilities = HtCapabilities::ONE_STREAM;
/// PSFs every 110 TU (section 3.2).
const PSF_INTERVAL_TU: u16 = 110;
/// Peers unheard for this long are dropped: 5 s, as legacy patch `owl-07`
/// raised it from 2, since a busy iPhone can miss several of our slots in a
/// row.
const PEER_TIMEOUT_US: u64 = 5_000_000;
/// How often the peer table is swept and the election run.
const TICK_US: u64 = 1_000_000;
/// How often each valid peer gets an ICMPv6 echo.
const ECHO_US: u64 = 3_000_000;
/// The echoes' identifier and payload.
const ECHO_ID: u16 = 0x4f77;
const ECHO_PAYLOAD: &[u8] = b"owly";
/// Packets waiting longer than this for their slot are dropped.
const PACKET_EXPIRY_US: u64 = 2_000_000;
/// A held SYN waits this long for its peer to turn valid.
const SYN_HOLD_US: u64 = 2_000_000;
/// Unicast packets waiting for their peer's slot at most. Beyond it the
/// oldest is dropped, so a host should stop handing in packets while
/// [`Node::backlog`] is this long, as legacy stopped reading `awdl0`.
pub const UNICAST_QUEUE: usize = 128;
/// Multicast packets waiting at most, as many as legacy kept.
const MULTICAST_QUEUE: usize = 16;
const HELD_SYNS: usize = 128;
/// Most peers tracked by default. A new one beyond this takes the place of
/// the peer heard from longest ago, so spoofed peers can't lock a real one
/// out: a real peer is heard every few hundred milliseconds, and keeping
/// hundreds of fakes fresher than that takes more airtime than the channel
/// has (SEC-11).
pub const MAX_PEERS: usize = 512;
/// Frames sent for one input at most; the rest follow half a millisecond
/// later, so the host's queue isn't flooded.
const BURST: usize = 64;
const BURST_PAUSE_US: u64 = 500;
/// The most packets in one A-MSDU.
const AMSDU_PACKETS: usize = 8;
/// What a peer that announces no HT capabilities is assumed to take.
const AMSDU_DEFAULT_MAX: usize = 3839;

struct Queued {
    packet: Ipv6Packet,
    at: Time,
}

/// An AWDL node.
pub struct Node {
    cfg: Config,
    clock: Clock,
    election: Election,
    sequence: Sequence,
    peers: BTreeMap<MacAddr, Peer>,
    unicast: VecDeque<Queued>,
    multicast: VecDeque<Queued>,
    held: VecDeque<Queued>,
    seq: u16,
    awdl_seq: u16,
    echo_seq: u16,
    next_psf: Time,
    next_mif: Time,
    next_tick: Time,
    next_echo: Time,
    /// Set when a burst was cut short.
    resume: Option<Time>,
    /// The sync master and its channel, while its sequence has no slot on
    /// ours (a shared radio).
    no_overlap: Option<(MacAddr, u8)>,
    stats: Stats,
}

impl Node {
    pub fn new(cfg: Config, now: Time) -> Node {
        let clock = Clock::new(now);
        Node {
            election: Election::own(cfg.addr),
            sequence: Sequence::fixed(cfg.radio.channel),
            next_psf: now.plus(PSF_INTERVAL_TU as u64 * TU),
            next_mif: now,
            next_tick: now.plus(TICK_US),
            next_echo: now.plus(ECHO_US),
            clock,
            cfg,
            peers: BTreeMap::new(),
            unicast: VecDeque::new(),
            multicast: VecDeque::new(),
            held: VecDeque::new(),
            seq: 0,
            awdl_seq: 0,
            echo_seq: 0,
            resume: None,
            no_overlap: None,
            stats: Stats::default(),
        }
    }

    /// Takes one input and returns what to do about it, ending with the
    /// time to be called back.
    pub fn handle(&mut self, input: Input) -> impl Iterator<Item = Action> + use<> {
        let mut out = Vec::new();
        let now = match input {
            Input::Frame {
                rx_time,
                rssi,
                bytes,
            } => {
                self.receive(rx_time, rssi, bytes, &mut out);
                rx_time
            }
            Input::Timer(now) => now,
            Input::Outbound { now, packet } => {
                self.enqueue(now, packet, &mut out);
                now
            }
        };
        self.service(now, &mut out);
        out.push(Action::ArmTimer(self.deadline(now)));
        out.into_iter()
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn peers(&self) -> impl Iterator<Item = &Peer> {
        self.peers.values()
    }

    pub fn peer(&self, mac: MacAddr) -> Option<&Peer> {
        self.peers.get(&mac)
    }

    pub fn election(&self) -> &Election {
        &self.election
    }

    /// The channel sequence it advertises.
    pub fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Whether a frame to `to` may go now: for a host that couldn't send
    /// one when asked and wants to try again.
    pub fn may_send(&self, to: MacAddr, now: Time) -> bool {
        self.send_wait(to, now) == Some(0)
    }

    /// How long until a frame to `to` may go, 0 for now; `None` when `to`
    /// is no longer a peer, so the frame never will.
    pub fn send_wait(&self, to: MacAddr, now: Time) -> Option<u64> {
        if to.is_multicast() {
            return Some(self.multicast_wait(now));
        }
        self.peers.get(&to).map(|p| self.unicast_wait(p, now))
    }

    /// Unicast packets waiting for their peer's slot (see [`UNICAST_QUEUE`]).
    pub fn backlog(&self) -> usize {
        self.unicast.len()
    }

    /// While the radio shares its channel and the sync master's sequence has
    /// no slot on it: the master, and the channel it's on most. The node
    /// keeps advertising what it had meanwhile.
    pub fn no_overlap(&self) -> Option<(MacAddr, u8)> {
        self.no_overlap
    }

    fn next_seq(&mut self) -> u16 {
        let s = self.seq;
        self.seq = (s + 1) & 0x0fff;
        s
    }

    fn fixed(&self) -> bool {
        self.cfg.radio.presence == Presence::Fixed
    }
}

mod receive;
mod schedule;
