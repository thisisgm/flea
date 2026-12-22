use zbus::AsyncDrop;

use super::*;
use crate::radio::announce::Content;

impl Holder {
    async fn unwatch(&mut self) {
        if let Some(watch) = self.owner_watch.take() {
            watch.async_drop().await;
        }
    }
}

impl<B: Backend> Task<B> {
    pub(super) async fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Acquire {
                owner,
                duration,
                mode,
                reply,
            } => {
                let r = self.acquire(owner, duration, mode).await;
                let _ = reply.send(r);
            }
            Cmd::Release {
                owner,
                root,
                lease,
                reply,
            } => {
                let r = match self.check(&owner, root, lease) {
                    Ok(()) => self.remove_matching("released", |h| h.id == lease).await,
                    Err(e) => Err(e),
                };
                let _ = reply.send(r);
            }
            Cmd::Announce {
                owner,
                lease,
                frame,
                reply,
            } => {
                let result = self.announce(&owner, lease, &frame);
                let _ = reply.send(result);
            }
            Cmd::Shutdown => unreachable!("handled by the loop"),
        }
    }

    fn announce(
        &mut self,
        owner: &OwnedUniqueName,
        lease: u64,
        frame: &[u8],
    ) -> Result<(), ApiError> {
        self.check(owner, false, lease)?;
        let live = self
            .live
            .as_mut()
            .ok_or_else(|| ApiError::StaleLease("The radio lease has ended.".into()))?;
        let now = Instant::now();
        if live
            .last_announce
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(50))
        {
            return Err(ApiError::NotNow("Announcement rate exceeded.".into()));
        }
        live.last_announce = Some(now);
        let content = crate::radio::announce::transmit(&live.link, frame)
            .map_err(|error| ApiError::NoRadio(error.to_string()))?;
        match content {
            Content::Announcement(records) => {
                live.advertiser = Some(lease);
                self.backend.advertise(&records);
            }
            Content::Goodbye => self.withdraw(&[lease]),
            Content::Query | Content::Response => {}
        }
        Ok(())
    }

    /// Stops the radio carrying a receiver's records once one of `leases`,
    /// which ended or said goodbye, was the one that announced them.
    fn withdraw(&mut self, leases: &[u64]) {
        if let Some(live) = &mut self.live
            && live.advertiser.is_some_and(|id| leases.contains(&id))
        {
            live.advertiser = None;
            self.backend.advertise(&[]);
        }
    }

    /// The lease is the current one, and `owner`'s, or detached and
    /// `owner` root.
    pub(super) fn check(
        &self,
        owner: &OwnedUniqueName,
        root: bool,
        lease: u64,
    ) -> Result<(), ApiError> {
        if self.live.as_ref().is_some_and(|live| {
            live.holders.iter().any(|h| {
                h.id == lease && (&h.owner == owner || h.mode == AcquireMode::Detached && root)
            })
        }) {
            Ok(())
        } else {
            Err(ApiError::StaleLease(format!(
                "Lease {lease} isn't held by this caller."
            )))
        }
    }

    pub(super) async fn acquire(
        &mut self,
        owner: OwnedUniqueName,
        duration: u32,
        mode: AcquireMode,
    ) -> Result<(u64, LinkInfo), ApiError> {
        if self.live.as_ref().is_some_and(|live| !live.admits(mode)) {
            return Err(ApiError::Busy("AirDrop's radio is in use.".into()));
        }
        let detached = mode == AcquireMode::Detached;
        let owner_watch = if detached {
            None
        } else {
            // Watch this unique name's disconnect before checking that it is present.
            let watch = DBusProxy::new(&self.conn)
                .await
                .map_err(|e| ApiError::NoRadio(e.to_string()))?
                .receive_name_owner_changed_with_args(&[(0, owner.as_str()), (2, "")])
                .await
                .map_err(|e| ApiError::NoRadio(e.to_string()))?;
            if !self.owner_present(&owner).await {
                watch.async_drop().await;
                return Err(ApiError::NoRadio("The caller left.".into()));
            }
            Some(watch)
        };
        self.next += 1;
        let id = self.next;
        let duration = Duration::from_secs(duration.into());
        if let Some(live) = &mut self.live {
            live.holders.push(Holder {
                id,
                owner,
                mode,
                expires: Instant::now() + duration,
                owner_watch,
            });
            let info = live.info.clone();
            self.publish_holders().await;
            return Ok((id, info));
        }
        self.set_state("starting", 0, id, "acquire").await;
        let link = match self.backend.up().await {
            Ok(link) => link,
            Err(e) => {
                if let Some(watch) = owner_watch {
                    watch.async_drop().await;
                }
                tracing::warn!("the radio didn't come up: {e}");
                self.set_state("idle", 0, id, &format!("failed: {e}")).await;
                return Err(match e.kind {
                    ErrorKind::NotNow => ApiError::NotNow(e.message),
                    ErrorKind::NoRadio => ApiError::NoRadio(e.message),
                });
            }
        };
        let info = LinkInfo {
            backend: link.backend.into(),
            interface: link.name.clone(),
            index: link.index,
            mac: link.mac.to_string(),
            address: link.addr.to_string(),
            announce: link.announce,
        };
        self.live = Some(Live {
            holders: vec![Holder {
                id,
                owner: owner.clone(),
                mode,
                expires: Instant::now() + duration,
                owner_watch,
            }],
            link,
            info: info.clone(),
            last_announce: None,
            advertiser: None,
        });
        if !detached && !self.owner_present(&owner).await {
            self.end("owner-gone").await;
            return Err(ApiError::NoRadio("The caller left.".into()));
        }
        tracing::info!(lease = id, owner = %owner, detached, "{} up at {}", info.interface, info.address);
        self.publish_holders().await;
        self.set_link(Some(info.clone())).await;
        self.set_state("up", id, id, "acquired").await;
        self.peers().await;
        Ok((id, info))
    }

    async fn owner_present(&self, owner: &OwnedUniqueName) -> bool {
        match DBusProxy::new(&self.conn).await {
            Ok(dbus) => dbus
                .name_has_owner(BusName::from(owner.as_ref()))
                .await
                .unwrap_or(false),
            Err(_) => false,
        }
    }

    pub(super) async fn remove_matching(
        &mut self,
        reason: &str,
        matches: impl Fn(&Holder) -> bool,
    ) -> Result<(), ApiError> {
        let Some(live) = &mut self.live else {
            return Ok(());
        };
        if live.holders.iter().all(&matches) {
            if !self.end(reason).await {
                return Err(ApiError::NoRadio("Wi-Fi restoration failed.".into()));
            }
        } else {
            let mut removed: Vec<_> = live
                .holders
                .extract_if(.., |holder| matches(holder))
                .collect();
            if removed.is_empty() {
                return Ok(());
            }
            let ids: Vec<_> = removed.iter().map(|holder| holder.id).collect();
            self.withdraw(&ids);
            for holder in &mut removed {
                holder.unwatch().await;
            }
            self.publish_holders().await;
            for holder in removed {
                self.holder_ended(holder.id, reason).await;
            }
        }
        Ok(())
    }

    async fn publish_holders(&self) {
        let Some(live) = &self.live else { return };
        let changed = {
            let mut shared = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let id = live.holders[0].id;
            let changed = shared.lease != id;
            shared.lease = id;
            shared.holders = live.holders.iter().map(|h| h.id).collect();
            shared.expires = live.holders.iter().map(|h| h.expires).max();
            changed
        };
        if changed {
            let _ = self
                .iface
                .get()
                .await
                .lease_changed(self.iface.signal_emitter())
                .await;
        }
    }

    async fn holder_ended(&self, id: u64, reason: &str) {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_end = (id, reason.to_string());
        let emitter = self.iface.signal_emitter();
        let _ = self.iface.get().await.last_end_changed(emitter).await;
        let _ = Radio::lease_ended(emitter, id, reason).await;
    }

    /// Ends the physical radio session and any remaining holders.
    pub(super) async fn end(&mut self, reason: &str) -> bool {
        let Some(Live {
            mut holders, link, ..
        }) = self.live.take()
        else {
            return true;
        };
        let id = holders[0].id;
        for holder in &mut holders {
            holder.unwatch().await;
        }
        tracing::info!(lease = id, "ending the lease: {reason}");
        self.set_state("stopping", id, id, reason).await;
        drop(link);
        let restored = match self.backend.down().await {
            Ok(()) => true,
            Err(error) => {
                tracing::error!("taking the radio down: {error}");
                false
            }
        };
        let reason = if restored {
            reason
        } else {
            "wifi_restore_failed"
        };
        {
            let mut shared = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            shared.expires = None;
            shared.holders.clear();
            shared.peers.clear();
        }
        let _ = self
            .iface
            .get()
            .await
            .peers_changed(self.iface.signal_emitter())
            .await;
        self.set_link(None).await;
        for holder in holders.into_iter().rev() {
            self.holder_ended(holder.id, reason).await;
        }
        self.set_state("idle", 0, id, reason).await;
        restored
    }

    /// Sets the `State` and `Lease` properties, and signals the change for
    /// lease `about`.
    pub(super) async fn set_state(
        &self,
        state: &'static str,
        lease: u64,
        about: u64,
        reason: &str,
    ) {
        let changed_lease = {
            let mut s = self
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            s.state = state;
            let changed = s.lease != lease;
            s.lease = lease;
            changed
        };
        let emitter = self.iface.signal_emitter();
        let iface = self.iface.get().await;
        let _ = iface.state_changed(emitter).await;
        if changed_lease {
            let _ = iface.lease_changed(emitter).await;
        }
        let _ = Radio::radio_state(emitter, about, state, reason).await;
    }

    /// Publishes the link for status queries as the radio comes up or goes down.
    pub(super) async fn set_link(&self, link: Option<LinkInfo>) {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .link = link;
        let _ = self
            .iface
            .get()
            .await
            .link_changed(self.iface.signal_emitter())
            .await;
    }

    pub(super) async fn peers(&mut self) {
        let Some(live) = &mut self.live else { return };
        let now = live.link.peers.borrow_and_update().clone();
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .peers = now;
        let _ = self
            .iface
            .get()
            .await
            .peers_changed(self.iface.signal_emitter())
            .await;
    }
}
