use super::*;

impl Node {
    pub(super) fn enqueue(&mut self, now: Time, packet: Ipv6Packet, out: &mut Vec<Action>) {
        if packet.dst == self.cfg.addr {
            out.push(Action::Deliver(packet));
            return;
        }
        let queue = if packet.dst.is_multicast() {
            if self.multicast.len() == MULTICAST_QUEUE {
                self.multicast.pop_front();
                self.stats.dropped_queue_full += 1;
            }
            &mut self.multicast
        } else {
            if !self.peers.contains_key(&packet.dst) {
                self.stats.dropped_no_peer += 1;
                return;
            }
            if self.unicast.len() == UNICAST_QUEUE {
                self.unicast.pop_front();
                self.stats.dropped_queue_full += 1;
            }
            &mut self.unicast
        };
        queue.push_back(Queued { packet, at: now });
    }

    pub(super) fn service(&mut self, now: Time, out: &mut Vec<Action>) {
        if now >= self.next_tick {
            self.tick(now, out);
            while self.next_tick <= now {
                self.next_tick = self.next_tick.plus(TICK_US);
            }
        }
        if now >= self.next_psf {
            let f = self.action_frame(now, frame::subtype::PSF);
            out.push(Action::Transmit { at: now, frame: f });
            let interval = PSF_INTERVAL_TU as u64 * TU;
            while self.next_psf <= now {
                self.next_psf = self.next_psf.plus(interval);
            }
        }
        if now >= self.next_mif {
            // In the middle of the slot.
            let f = self.action_frame(now, frame::subtype::MIF);
            out.push(Action::Transmit { at: now, frame: f });
            self.next_mif = now.plus(self.clock.next_slot_us(now) + SLOT_US / 2);
        }
        if self.cfg.neighbour_echo && now >= self.next_echo {
            self.next_echo = now.plus(ECHO_US);
            self.echo_seq = self.echo_seq.wrapping_add(1);
            let peers: Vec<MacAddr> = self
                .peers
                .values()
                .filter(|p| p.valid)
                .map(|p| p.mac)
                .collect();
            for mac in peers {
                let p = Ipv6Packet::echo_request(
                    self.cfg.addr,
                    mac,
                    ECHO_ID,
                    self.echo_seq,
                    ECHO_PAYLOAD,
                );
                self.enqueue(now, p, out);
            }
        }
        self.resume = None;
        let mut sent = 0;
        self.send_multicast(now, &mut sent, out);
        self.send_unicast(now, &mut sent, out);
        if sent >= BURST {
            self.resume = Some(now.plus(BURST_PAUSE_US));
        }
    }

    /// Drops the peer heard from longest ago. The election runs without it
    /// at the next tick, as for one that timed out.
    pub(super) fn evict_stalest(&mut self, out: &mut Vec<Action>) {
        let Some(stalest) = self.peers.values().min_by_key(|p| p.last_seen) else {
            return;
        };
        let (mac, valid) = (stalest.mac, stalest.valid);
        self.peers.remove(&mac);
        self.stats.peers_evicted += 1;
        if valid {
            out.push(Action::PeerDown(mac));
        }
    }

    pub(super) fn tick(&mut self, now: Time, out: &mut Vec<Action>) {
        let gone: Vec<(MacAddr, bool)> = self
            .peers
            .values()
            .filter(|p| now.since(p.last_seen) > PEER_TIMEOUT_US)
            .map(|p| (p.mac, p.valid))
            .collect();
        for (mac, valid) in gone {
            self.peers.remove(&mac);
            if valid {
                out.push(Action::PeerDown(mac));
            }
        }
        // Packets for a peer that's gone never go, and would hold up the
        // host until they expired.
        let before = self.unicast.len();
        let peers = &self.peers;
        self.unicast.retain(|q| peers.contains_key(&q.packet.dst));
        self.stats.dropped_no_peer += (before - self.unicast.len()) as u64;
        let expired = |q: &Queued, limit: u64| now.since(q.at) >= limit;
        let before = self.unicast.len() + self.multicast.len();
        self.unicast.retain(|q| !expired(q, PACKET_EXPIRY_US));
        self.multicast.retain(|q| !expired(q, PACKET_EXPIRY_US));
        self.stats.dropped_expired += (before - self.unicast.len() - self.multicast.len()) as u64;
        self.held.retain(|q| !expired(q, SYN_HOLD_US));
        let ranking = self.cfg.radio.presence.ranking();
        self.election.run(
            self.peers.values().filter(|p| p.valid).map(|p| &p.election),
            ranking,
        );
        self.adopt_sequence();
    }

    /// The sequence to advertise: derived from the sync master's, as the
    /// radio's presence allows.
    pub(super) fn adopt_sequence(&mut self) {
        let home = self.cfg.radio.channel;
        let master = if self.election.is_master() {
            None
        } else {
            self.peers.get(&self.election.sync).and_then(|p| p.sequence)
        };
        self.no_overlap = None;
        self.sequence = match (self.cfg.radio.presence, master) {
            (Presence::Fixed, _) | (_, None) => Sequence::fixed(home),
            (Presence::Share, Some(theirs)) => {
                let (ours, kept) = theirs.intersect(home.0);
                if kept == 0 {
                    // Rather than announce that we're never available,
                    // which would have the phone stop addressing us, keep
                    // what we had.
                    self.stats.no_overlap += 1;
                    self.no_overlap = Some((self.election.sync, theirs.dominant(0)));
                    return;
                }
                ours
            }
        };
    }

    pub(super) fn action_frame(&mut self, now: Time, subtype: u8) -> Frame {
        let seq = self.next_seq();
        let own = Own {
            addr: self.cfg.addr,
            name: &self.cfg.name,
            devclass: DEVCLASS,
            channel: self.cfg.radio.channel.0,
            master_channel: self.cfg.radio.channel,
            next_tu: self.clock.next_slot_tu(now),
            aw_counter: self.clock.current_aw(now),
            psf_interval_tu: PSF_INTERVAL_TU,
            sequence: &self.sequence,
            election: &self.election,
            ht: Some(HT),
        };
        let mif = subtype == frame::subtype::MIF;
        let bytes = frame::action_frame(self.cfg.addr, seq, subtype, now.micros() as u32, |out| {
            tlv::put_all(out, &own, mif)
        });
        self.stats.tx_action += 1;
        Frame {
            bytes,
            to: MacAddr::BROADCAST,
            rate: TxRate::BASIC,
            no_ack: false,
        }
    }

    /// The channel we're on in slot `slot` as far as sending goes.
    pub(super) fn own_channel(&self, slot: usize) -> u8 {
        if self.fixed() {
            self.cfg.radio.channel.0
        } else {
            self.sequence.channel(slot)
        }
    }

    pub(super) fn same_channel(&self, peer: &Peer, t: Time) -> bool {
        let slot = self.clock.slot(t);
        let own = self.own_channel(slot);
        let theirs = peer.sequence.map_or(0, |s| s.channel(slot));
        own != 0 && own == theirs
    }

    /// AWDL-16: how long until unicast to `peer` may go, 0 for now: in a
    /// slot both are on the same channel, clear of the 3 TU guard at its
    /// edges unless the neighbouring slot is shared too.
    pub(super) fn unicast_wait(&self, peer: &Peer, now: Time) -> u64 {
        let next = self.clock.next_slot_us(now);
        if !self.same_channel(peer, now) {
            return next;
        }
        let g = UNICAST_GUARD_US;
        if next < g {
            if self.same_channel(peer, now.plus(SLOT_US)) {
                0
            } else {
                next + g
            }
        } else if SLOT_US - next < g {
            if self.same_channel(peer, now.minus(SLOT_US)) {
                0
            } else {
                g - (SLOT_US - next)
            }
        } else {
            0
        }
    }

    /// AWDL-16: how long until multicast may go: in slots 0 and 10, where
    /// Apple devices send it, clear of a 16 TU guard. A fixed radio sends
    /// it in any slot with the unicast guard, since the first AW may be all
    /// a peer spends on its channel (patch `owl-03`).
    pub(super) fn multicast_wait(&self, now: Time) -> u64 {
        let guard = if self.fixed() {
            UNICAST_GUARD_US
        } else {
            MULTICAST_GUARD_US
        };
        let wait = self.clock.edge_wait(now, guard);
        if wait > 0 || self.fixed() || matches!(self.clock.slot(now), 0 | 10) {
            return wait;
        }
        self.clock.next_slot_us(now) + guard
    }

    pub(super) fn send_multicast(&mut self, now: Time, sent: &mut usize, out: &mut Vec<Action>) {
        while *sent < BURST && !self.multicast.is_empty() && self.multicast_wait(now) == 0 {
            let q = self.multicast.pop_front().expect("not empty");
            let seq = self.next_seq();
            let awdl_seq = self.awdl_seq;
            self.awdl_seq = self.awdl_seq.wrapping_add(1);
            let bytes =
                frame::data_frame(self.cfg.addr, q.packet.dst, seq, awdl_seq, &q.packet.data);
            self.stats.tx_multicast += 1;
            *sent += 1;
            out.push(Action::Transmit {
                at: now,
                frame: Frame {
                    bytes,
                    to: q.packet.dst,
                    rate: self.cfg.rate.for_peer(None),
                    no_ack: false,
                },
            });
        }
    }

    pub(super) fn send_unicast(&mut self, now: Time, sent: &mut usize, out: &mut Vec<Action>) {
        if self.unicast.is_empty() {
            return;
        }
        let mut waiting: VecDeque<Queued> = VecDeque::new();
        let mut items: VecDeque<Queued> = core::mem::take(&mut self.unicast);
        let mut blocked: Vec<MacAddr> = Vec::new();
        while let Some(q) = items.pop_front() {
            let dst = q.packet.dst;
            let open = *sent < BURST
                && !blocked.contains(&dst)
                && self
                    .peers
                    .get(&dst)
                    .is_some_and(|p| self.unicast_wait(p, now) == 0);
            if !open {
                if !blocked.contains(&dst) {
                    blocked.push(dst);
                }
                waiting.push_back(q);
                continue;
            }
            let peer = &self.peers[&dst];
            let rate = self.cfg.rate.for_peer(peer.ht.as_ref());
            let mut batch = Vec::from([q]);
            if self.cfg.transmit.amsdu && peer.ht.is_some() {
                let limit = peer
                    .ht
                    .map_or(AMSDU_DEFAULT_MAX, |h| h.max_amsdu())
                    .min(self.cfg.max_frame.saturating_sub(frame::HEADER_LEN + 2));
                let mut len = frame::amsdu_subframe_len(batch[0].packet.data.len());
                let mut rest = VecDeque::new();
                while let Some(next) = items.pop_front() {
                    let add = frame::amsdu_subframe_len(next.packet.data.len()) + 3;
                    if next.packet.dst == dst && batch.len() < AMSDU_PACKETS && len + add <= limit {
                        len += add;
                        batch.push(next);
                    } else {
                        rest.push_back(next);
                    }
                }
                items = rest;
            }
            let seq = self.next_seq();
            let awdl_seq = self.awdl_seq;
            self.awdl_seq = self.awdl_seq.wrapping_add(batch.len() as u16);
            let bytes = if batch.len() == 1 {
                frame::data_frame(self.cfg.addr, dst, seq, awdl_seq, &batch[0].packet.data)
            } else {
                let packets: Vec<&[u8]> = batch.iter().map(|q| q.packet.data.as_slice()).collect();
                self.stats.tx_amsdu += 1;
                frame::amsdu_frame(self.cfg.addr, dst, seq, awdl_seq, &packets)
            };
            self.stats.tx_unicast += batch.len() as u64;
            *sent += 1;
            out.push(Action::Transmit {
                at: now,
                frame: Frame {
                    bytes,
                    to: dst,
                    rate,
                    no_ack: self.cfg.transmit.no_ack,
                },
            });
        }
        self.unicast = waiting;
    }

    /// When to be called back.
    pub(super) fn deadline(&self, now: Time) -> Time {
        let mut t = self.next_tick.min(self.next_psf).min(self.next_mif);
        if self.cfg.neighbour_echo {
            t = t.min(self.next_echo);
        }
        if let Some(r) = self.resume {
            t = t.min(r);
        }
        if !self.multicast.is_empty() {
            t = t.min(now.plus(self.multicast_wait(now).max(1)));
        }
        let mut seen: Vec<MacAddr> = Vec::new();
        for q in &self.unicast {
            if seen.contains(&q.packet.dst) {
                continue;
            }
            seen.push(q.packet.dst);
            if let Some(p) = self.peers.get(&q.packet.dst) {
                t = t.min(now.plus(self.unicast_wait(p, now).max(1)));
            }
        }
        t.max(now)
    }
}
