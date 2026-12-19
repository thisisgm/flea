use super::*;

/// How late the node's timers fire, in uss.
#[derive(Default)]
pub(super) struct Lateness {
    count: u64,
    total: u64,
    max: u64,
}

/// What the radio refused.
#[derive(Default)]
pub(super) struct TxStats {
    /// Frames it had no room for, each time.
    again: u64,
    /// Frames given up on: action frames at once, others when their peer
    /// went or their time ran out.
    dropped: u64,
}

pub(super) struct Driver<A, N> {
    pub(super) node: Node,
    pub(super) epoch: Instant,
    pub(super) air: A,
    pub(super) netif: N,
    pub(super) peers: watch::Sender<Vec<PeerInfo>>,
    pub(super) stopped: watch::Receiver<bool>,
    /// Data frames the radio had no room for, with when the node sent them.
    pub(super) unicast: VecDeque<(Time, Frame)>,
    pub(super) multicast: VecDeque<(Time, Frame)>,
    /// The radio's queue was full at the last try.
    pub(super) full: bool,
    /// The no-overlap last logged.
    pub(super) overlap: Option<(MacAddr, u8)>,
    pub(super) tx: TxStats,
    pub(super) timer: Time,
    pub(super) lateness: Lateness,
}

impl<A: Air, N: Netif> Driver<A, N> {
    pub(super) fn now(&self) -> Time {
        Time(self.epoch.elapsed().as_micros() as u64 + 1)
    }

    pub(super) fn instant(&self, t: Time) -> tokio::time::Instant {
        tokio::time::Instant::from_std(self.epoch + Duration::from_micros(t.0.saturating_sub(1)))
    }

    pub(super) fn handle(&mut self, input: Input) {
        let actions: Vec<Action> = self.node.handle(input).collect();
        for a in actions {
            match a {
                Action::Transmit { at, frame } => self.transmit(at, frame),
                Action::ArmTimer(t) => self.timer = t,
                Action::PeerUp(p) => {
                    tracing::info!("add peer {} ({})", p.mac, p.name);
                    self.netif.peer_up(p.mac);
                    self.publish_peers();
                }
                Action::PeerDown(m) => {
                    tracing::info!("remove peer {m}");
                    self.netif.peer_down(m);
                    self.publish_peers();
                }
                Action::Deliver(p) => self.netif.deliver(p),
            }
        }
        self.log_overlap();
    }

    /// Says when a shared radio's channel stops or starts overlapping the
    /// master's sequence, as legacy's `NO OVERLAP` line did: the phone then
    /// never addresses us, and nothing else explains the silence.
    pub(super) fn log_overlap(&mut self) {
        let now = self.node.no_overlap();
        if now == self.overlap {
            return;
        }
        match now {
            Some((master, wants)) => tracing::info!(
                "NO OVERLAP with {master} on ch {} - peer wants ch {wants}",
                self.node.config().radio.channel.0
            ),
            None => tracing::info!("overlap with the master's sequence again"),
        }
        self.overlap = now;
    }

    pub(super) fn transmit(&mut self, at: Time, frame: Frame) {
        let cfg = self.node.config();
        if cfg.transmit.unicast_groups && frame.to.is_multicast() {
            let no_ack = cfg.transmit.no_ack;
            // A peer address comes from the air. A group address would
            // recurse into this branch and could never be a unicast copy.
            let peers: Vec<MacAddr> = self
                .node
                .peers()
                .map(|p| p.mac)
                .filter(|mac| !mac.is_multicast())
                .collect();
            for mac in peers {
                let mut copy = frame.clone();
                copy.bytes[4..10].copy_from_slice(&mac.0);
                copy.to = mac;
                copy.no_ack = no_ack;
                self.transmit(at, copy);
            }
            return;
        }
        if frame.is_action() {
            // Built for this moment, its sync TLVs and timestamp with it: by
            // the next try it would be stale, and the next PSF or MIF is
            // never far off. Legacy dropped them too.
            if self.air.send(frame).is_err() {
                self.full = true;
                self.tx.again += 1;
                self.tx.dropped += 1;
            }
            return;
        }
        let queue = if frame.to.is_multicast() {
            &mut self.multicast
        } else {
            &mut self.unicast
        };
        if !queue.is_empty() {
            // In order behind those already waiting.
            queue.push_back((at, frame));
            return;
        }
        if let Err(frame) = self.air.send(frame) {
            self.full = true;
            self.tx.again += 1;
            queue.push_back((at, frame));
        }
    }

    /// Tries again what the radio had no room for, while it may still go,
    /// until the radio refuses one again.
    pub(super) fn flush_retries(&mut self) {
        let now = self.now();
        self.full = false;
        while let Some((at, frame)) = self.multicast.pop_front() {
            // Only while its slot lasts.
            if now.since(at) > RETRY_US || !self.node.may_send(frame.to, now) {
                self.tx.dropped += 1;
                continue;
            }
            if let Err(frame) = self.air.send(frame) {
                self.multicast.push_front((at, frame));
                self.full = true;
                self.tx.again += 1;
                break;
            }
        }
        // Unicast waits for its peer's next slot, in order for each peer.
        let mut kept = VecDeque::new();
        while let Some((at, frame)) = self.unicast.pop_front() {
            match self.node.send_wait(frame.to, now) {
                None => self.tx.dropped += 1,
                Some(_) if now.since(at) > UNICAST_HOLD_US => self.tx.dropped += 1,
                Some(0) if !self.full => {
                    if let Err(frame) = self.air.send(frame) {
                        self.full = true;
                        self.tx.again += 1;
                        kept.push_back((at, frame));
                    }
                }
                Some(_) => kept.push_back((at, frame)),
            }
        }
        self.unicast = kept;
    }

    /// When to try the frames waiting again, if any are.
    pub(super) fn retry_at(&self) -> Option<tokio::time::Instant> {
        if self.full || !self.multicast.is_empty() {
            return Some(tokio::time::Instant::now() + RETRY_PAUSE);
        }
        let now = self.now();
        // A peer that's gone (no wait) has its frames dropped at once.
        let wait = self
            .unicast
            .iter()
            .map(|(_, f)| self.node.send_wait(f.to, now).unwrap_or(0))
            .min()?;
        Some(self.instant(now.plus(wait.max(1))))
    }

    /// Whether to read the host's next packet. Not while as many as the
    /// node queues wait already, as legacy stopped reading `awdl0` while it
    /// held a frame: the host's queue holds them meanwhile, and drops the newest
    /// when full rather than the node dropping its oldest.
    pub(super) fn takes_outbound(&self) -> bool {
        self.node.backlog() + self.unicast.len() < UNICAST_QUEUE
    }

    pub(super) fn publish_peers(&self) {
        let peers: Vec<PeerInfo> = self
            .node
            .peers()
            .filter(|p| p.valid)
            .map(|p| p.info())
            .collect();
        self.peers.send_if_modified(|p| {
            let changed = *p != peers;
            if changed {
                p.clone_from(&peers);
            }
            changed
        });
    }

    pub(super) fn log_stats(&mut self) {
        let s = self.node.stats();
        let l = &self.lateness;
        tracing::info!(
            "STATS tx_action {} tx_unicast {} tx_multicast {} tx_amsdu {} | radio full {} gave up {} | rx_action {} rx_data {} rx_malformed {} delivered {} | dropped no_peer {} queue {} expired {} | syn held {} released {} | no_overlap {} | timer late avg {} uss max {} uss",
            s.tx_action,
            s.tx_unicast,
            s.tx_multicast,
            s.tx_amsdu,
            self.tx.again,
            self.tx.dropped,
            s.rx_action,
            s.rx_data,
            s.rx_malformed,
            s.delivered,
            s.dropped_no_peer,
            s.dropped_queue_full,
            s.dropped_expired,
            s.syn_held,
            s.syn_released,
            s.no_overlap,
            l.total.checked_div(l.count).unwrap_or(0),
            l.max,
        );
        self.lateness = Lateness::default();
    }
}

pub(super) async fn run<A: Air, N: Netif>(mut d: Driver<A, N>) -> Result<(), String> {
    let mut stats = tokio::time::interval(STATS_EVERY);
    let mut peers = tokio::time::interval(Duration::from_secs(1));
    let now = d.now();
    d.handle(Input::Timer(now));
    loop {
        let wake = match d.retry_at() {
            Some(retry) => d.instant(d.timer).min(retry),
            None => d.instant(d.timer),
        };
        tokio::select! {
            biased;
            _ = d.stopped.changed() => return Ok(()),
            r = d.air.recv() => match r {
                Ok(rx) => {
                    let now = d.now();
                    d.handle(Input::Frame { rx_time: now, rssi: rx.rssi, bytes: &rx.bytes });
                }
                Err(e) => return Err(e.to_string()),
            },
            r = d.netif.recv(), if d.takes_outbound() => match r {
                Ok(packet) => {
                    let now = d.now();
                    d.handle(Input::Outbound { now, packet });
                }
                Err(e) => return Err(e.to_string()),
            },
            _ = tokio::time::sleep_until(wake) => {
                let now = d.now();
                if now >= d.timer {
                    let late = now.since(d.timer);
                    let l = &mut d.lateness;
                    l.count += 1;
                    l.total += late;
                    l.max = l.max.max(late);
                    d.handle(Input::Timer(now));
                }
            }
            _ = stats.tick() => d.log_stats(),
            _ = peers.tick() => d.publish_peers(),
        }
        d.flush_retries();
    }
}
