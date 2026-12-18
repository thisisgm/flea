use super::*;

impl<B: Backend> Task<B> {
    pub(super) async fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Acquire {
                owner,
                duration,
                detached,
                reply,
            } => {
                let r = self.acquire(owner, duration, detached).await;
                let _ = reply.send(r);
            }
            Cmd::Release {
                owner,
                root,
                lease,
                reply,
            } => {
                let r = match self.check(&owner, root, lease) {
                    Ok(()) => {
                        self.end("released").await;
                        if self
                            .shared
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .last_end
                            .1
                            == "wifi_restore_failed"
                        {
                            Err(ApiError::NoRadio("Wi-Fi restoration failed.".into()))
                        } else {
                            Ok(())
                        }
                    }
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
        crate::radio::announce::transmit(&live.link, frame)
            .map_err(|error| ApiError::NoRadio(error.to_string()))
    }

    /// The lease is the current one, and `owner`'s, or detached and
    /// `owner` root.
    pub(super) fn check(
        &self,
        owner: &OwnedUniqueName,
        root: bool,
        lease: u64,
    ) -> Result<(), ApiError> {
        match &self.live {
            Some(l) if l.id == lease && (&l.owner == owner || l.owner_gone.is_none() && root) => {
                Ok(())
            }
            _ => Err(ApiError::StaleLease(format!(
                "Lease {lease} isn't held by this caller."
            ))),
        }
    }

    pub(super) async fn acquire(
        &mut self,
        owner: OwnedUniqueName,
        duration: u32,
        detached: bool,
    ) -> Result<(u64, LinkInfo), ApiError> {
        if let Some(l) = &self.live {
            return Err(ApiError::Busy(format!(
                "AirDrop's radio is in use (lease {}).",
                l.id
            )));
        }
        // Watched from before the radio comes up, so an owner that leaves
        // meanwhile isn't missed.
        let dbus = DBusProxy::new(&self.conn).await?;
        let owner_gone = if detached {
            None
        } else {
            Some(
                dbus.receive_name_owner_changed_with_args(&[(0, owner.as_str())])
                    .await?,
            )
        };
        self.next += 1;
        let id = self.next;
        self.set_state("starting", 0, id, "acquire").await;
        let link = match self.backend.up().await {
            Ok(link) => link,
            Err(e) => {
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
        let expires = Instant::now() + Duration::from_secs(duration.into());
        self.live = Some(Live {
            id,
            owner: owner.clone(),
            owner_gone,
            link,
            expires: Some(expires),
            last_announce: None,
        });
        if !detached
            && !dbus
                .name_has_owner(BusName::from(owner.as_ref()))
                .await
                .unwrap_or(false)
        {
            self.end("owner-gone").await;
            return Err(ApiError::NoRadio("The caller left.".into()));
        }
        tracing::info!(lease = id, owner = %owner, detached, "{} up at {}", info.interface, info.address);
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expires = Some(expires);
        self.set_link(Some(info.clone())).await;
        self.set_state("up", id, id, "acquired").await;
        self.peers().await;
        Ok((id, info))
    }

    /// Ends the lease, if there is one, and gives Wi-Fi back.
    pub(super) async fn end(&mut self, reason: &str) {
        let Some(live) = self.live.take() else {
            return;
        };
        let id = live.id;
        tracing::info!(lease = id, "ending the lease: {reason}");
        self.set_state("stopping", id, id, reason).await;
        drop(live);
        let reason = if let Err(error) = self.backend.down().await {
            tracing::error!("taking the radio down: {error}");
            "wifi_restore_failed"
        } else {
            reason
        };
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expires = None;
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .peers
            .clear();
        let _ = self
            .iface
            .get()
            .await
            .peers_changed(self.iface.signal_emitter())
            .await;
        self.set_link(None).await;
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_end = (id, reason.to_string());
        let _ = self
            .iface
            .get()
            .await
            .last_end_changed(self.iface.signal_emitter())
            .await;
        self.set_state("idle", 0, id, reason).await;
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

    /// Sets the `Link` property: the up link, for clients other than the
    /// lease's owner, such as `owly send` beside `owly radio up`.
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
