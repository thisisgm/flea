use super::*;

/// Watches AWDL, the monitor interface, hostapd and a concurrent session's
/// station until told to stop, and reports the first of them to fail as the
/// link lost; `awdl0` lasts as long as AWDL does. Hands hostapd back, for
/// reaping once the journal has stopped it.
pub(super) async fn supervise(
    ops: Arc<dyn Ops>,
    mut hostapd: Option<Child>,
    rejoin: Option<(String, u32, Duration)>,
    beside: Option<Beside>,
    mut failed: watch::Receiver<Option<String>>,
    mut stopped: watch::Receiver<bool>,
    state: watch::Sender<LinkState>,
) -> Option<Child> {
    let mut check = tokio::time::interval(Duration::from_secs(1));
    let mut rejoin_tick = rejoin.as_ref().map(|(_, _, every)| {
        let mut t = tokio::time::interval_at(tokio::time::Instant::now() + *every, *every);
        t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        t
    });
    let mut unanswered = 0;
    let lost = |why: String| {
        tracing::warn!("link lost: {why}");
        state.send_if_modified(|s| {
            let first = *s == LinkState::Up;
            if first {
                *s = LinkState::Lost(why);
            }
            first
        });
    };
    loop {
        tokio::select! {
            _ = stopped.changed() => break,
            Ok(()) = failed.changed() => {
                if let Some(why) = failed.borrow_and_update().clone() {
                    lost(why);
                }
            }
            _ = async {
                match rejoin_tick.as_mut() {
                    Some(t) => drop(t.tick().await),
                    None => std::future::pending().await,
                }
            } => {
                let Some((cell, freq, _)) = rejoin.clone() else { continue };
                let ops = ops.clone();
                let joined = tokio::task::spawn_blocking(move || {
                    let _ = ops.leave_ibss(&cell);
                    ops.join_ibss(&cell, freq)
                })
                .await;
                if let Ok(Err(e)) = joined {
                    tracing::warn!("rejoining the ad-hoc cell: {e}");
                }
            }
            _ = check.tick() => {
                // A driver that reloads (iwlwifi after a firmware crash)
                // takes the monitor interface with it (legacy #23).
                if !ops.exists(MONITOR) {
                    lost(format!("{MONITOR} is gone; the driver may have reloaded"));
                }
                // The hidden AP is only up while hostapd is: without it
                // nothing ACKs the phone.
                if let Some(child) = &mut hostapd
                    && let Ok(Some(status)) = child.try_wait()
                {
                    lost(format!("hostapd exited ({status})"));
                }
                if let Some(beside) = &beside {
                    let (freq, reachable) = {
                        let ops = ops.clone();
                        let station = beside.station.clone();
                        tokio::task::spawn_blocking(move || {
                            (ops.link_freq(&station), ops.gateway_reachable(&station))
                        })
                        .await
                        .unwrap_or((None, false))
                    };
                    // Roaming or a lost association can take the firmware's
                    // second channel with it; the session ends rather than
                    // carry on in a state nobody tested.
                    if freq != Some(beside.freq) {
                        lost(format!("{} left the AP it was on", beside.station));
                    }
                    unanswered = if reachable { 0 } else { unanswered + 1 };
                    if unanswered >= 3 {
                        lost(format!("{}'s gateway stopped answering", beside.station));
                    }
                }
            }
        }
    }
    hostapd
}
