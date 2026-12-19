use super::*;

impl Node {
    pub(super) fn receive(
        &mut self,
        now: Time,
        rssi: Option<i8>,
        bytes: &[u8],
        out: &mut Vec<Action>,
    ) {
        let parsed = match frame::parse(bytes) {
            Ok(p) => p,
            Err(_) => {
                self.stats.rx_malformed += 1;
                return;
            }
        };
        match parsed {
            Received::Action {
                header,
                subtype,
                tlvs,
                ..
            } if header.src != self.cfg.addr => {
                self.rx_action(now, rssi, header.src, subtype, tlvs, out)
            }
            Received::AddBaRequest {
                header,
                token,
                params,
                timeout,
            } if self.cfg.accept_addba
                && header.dst == self.cfg.addr
                && self.peers.contains_key(&header.src) =>
            {
                let seq = self.next_seq();
                let bytes =
                    frame::addba_response(self.cfg.addr, header.src, seq, token, params, timeout);
                out.push(Action::Transmit {
                    at: now,
                    frame: Frame {
                        bytes,
                        to: header.src,
                        rate: TxRate::BASIC,
                        no_ack: false,
                    },
                });
            }
            Received::Data {
                header,
                amsdu,
                body,
            } if header.src != self.cfg.addr => self.rx_data(now, &header, amsdu, body, out),
            _ => {}
        }
    }

    pub(super) fn rx_action(
        &mut self,
        now: Time,
        rssi: Option<i8>,
        src: MacAddr,
        subtype: u8,
        tlvs: &[u8],
        out: &mut Vec<Action>,
    ) {
        let known = self.peers.contains_key(&src);
        if let (Some(threshold), Some(r)) = (self.cfg.rssi_threshold, rssi) {
            let floor = if known {
                threshold.saturating_sub(5)
            } else {
                threshold
            };
            if r < floor {
                return;
            }
        }
        // Parsed whole before anything changes.
        let Ok(advert) = Advert::parse(tlvs) else {
            self.stats.rx_malformed += 1;
            return;
        };
        if !known && self.peers.len() >= self.cfg.max_peers.max(1) {
            self.evict_stalest(out);
        }
        self.stats.rx_action += 1;
        let ours = self.election.sync == src;
        let peer = self.peers.entry(src).or_insert_with(|| Peer::new(src, now));
        peer.last_seen = now;
        if rssi.is_some() {
            peer.rssi = rssi;
        }
        let up = peer.absorb(&advert, subtype == frame::subtype::MIF);
        if let Some(s) = advert.sync {
            peer.sync_offset_us =
                Some(self.clock.error_tu(now, s.next_tu, s.aw_counter) * TU as i64);
            // AWDL-7: follow the master's schedule.
            if ours {
                self.clock.update(now, s.next_tu, s.aw_counter);
            }
        }
        if up {
            let info = peer.info();
            out.push(Action::PeerUp(info));
            self.release_syns(src, out);
        }
    }

    pub(super) fn rx_data(
        &mut self,
        now: Time,
        header: &frame::Header,
        amsdu: bool,
        body: &[u8],
        out: &mut Vec<Action>,
    ) {
        let msdus = match frame::msdus(header, amsdu, body) {
            Ok(m) => m,
            Err(_) => {
                self.stats.rx_malformed += 1;
                return;
            }
        };
        self.stats.rx_data += 1;
        let src = header.src;
        let peer = self.peers.get_mut(&src);
        let (known, valid) = match peer {
            Some(p) => {
                // Data proves a peer is still there: an iPhone deep in a
                // transfer can go seconds between the action frames we hear
                // (patch `owl-07`).
                p.last_seen = now;
                (true, p.valid)
            }
            None => (false, false),
        };
        for m in msdus {
            // NET-3: IPv6 only. And never another node's unicast, which a
            // monitor hears too.
            if m.ethertype != 0x86dd || !(m.dst == self.cfg.addr || m.dst.is_multicast()) {
                continue;
            }
            let packet = Ipv6Packet {
                dst: m.dst,
                src: m.src,
                data: m.payload.to_vec(),
            };
            if valid {
                if packet.dst == self.cfg.addr && packet.is_echo_reply(ECHO_ID) {
                    continue;
                }
                self.stats.delivered += 1;
                out.push(Action::Deliver(packet));
            } else if packet.is_bare_syn_to(self.cfg.addr) {
                // A phone can open its connection before the MIF that makes
                // it valid. Delivered now, the kernel's answer would wait on
                // a neighbour entry that doesn't exist yet.
                self.hold_syn(now, packet);
            } else if known {
                // Legacy handed on data from any peer in its table.
                self.stats.delivered += 1;
                out.push(Action::Deliver(packet));
            }
        }
    }

    pub(super) fn hold_syn(&mut self, now: Time, packet: Ipv6Packet) {
        if self.held.iter().any(|q| q.packet == packet) {
            return;
        }
        if self.held.len() == HELD_SYNS {
            self.held.pop_front();
        }
        self.stats.syn_held += 1;
        self.held.push_back(Queued { packet, at: now });
    }

    pub(super) fn release_syns(&mut self, src: MacAddr, out: &mut Vec<Action>) {
        let held = core::mem::take(&mut self.held);
        for q in held {
            if q.packet.src == src {
                self.stats.syn_released += 1;
                self.stats.delivered += 1;
                out.push(Action::Deliver(q.packet));
            } else {
                self.held.push_back(q);
            }
        }
    }
}
