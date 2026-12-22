use std::future::poll_fn;
use std::task::Poll;

use futures_util::StreamExt;

use super::*;

pub async fn serve<B: Backend>(
    mut backend: B,
    probe: impl Fn() -> Capabilities + Send + Sync + 'static,
    opts: Options,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), String> {
    // Before any lease: a crash of flea-airdropd itself mustn't leave Wi-Fi down.
    if let Err(e) = backend.recover().await {
        return Err(format!("Could not undo the last radio session: {e}"));
    }
    let shared = Arc::new(Mutex::new(Shared {
        state: "idle",
        lease: 0,
        holders: Vec::new(),
        expires: None,
        link: None,
        peers: Vec::new(),
        last_end: (0, String::new()),
    }));
    let (tx, mut rx) = mpsc::channel(16);
    let radio = Radio {
        tx: tx.clone(),
        shared: shared.clone(),
        prober: Arc::new(probe),
        polkit: opts.polkit,
    };
    let conn = api::connect(opts.bus.as_deref())
        .await
        .map_err(|e| format!("connecting to the bus: {e}"))?;
    conn.object_server()
        .at(PATH, radio)
        .await
        .map_err(|e| e.to_string())?;
    conn.request_name(NAME)
        .await
        .map_err(|e| format!("taking {NAME} on the bus: {e}"))?;
    let iface = conn
        .object_server()
        .interface::<_, Radio>(PATH)
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!("serving {NAME}");

    tokio::spawn(async move {
        shutdown.await;
        let _ = tx.send(Cmd::Shutdown).await;
    });

    let mut task = Task {
        backend,
        conn,
        iface,
        shared,
        next: 0,
        live: None,
    };
    loop {
        let event = match task.live.as_mut() {
            None => Event::Cmd(rx.recv().await),
            Some(live) => {
                let expiry = live
                    .holders
                    .iter()
                    .map(|h| h.expires)
                    .min()
                    .expect("a live radio always has a holder");
                tokio::select! {
                    () = tokio::time::sleep_until(expiry) => Event::Expired,
                    owner = owner_gone(&mut live.holders) => Event::OwnerGone(owner),
                    cmd = rx.recv() => Event::Cmd(cmd),
                    Ok(()) = live.link.peers.changed() => Event::Peers,
                    Ok(()) = live.link.state.changed() => Event::State,
                }
            }
        };
        match event {
            Event::Cmd(None) | Event::Cmd(Some(Cmd::Shutdown)) => {
                task.end("stopped").await;
                tracing::info!("stopped");
                return Ok(());
            }
            Event::Cmd(Some(cmd)) => task.handle(cmd).await,
            Event::Expired => {
                let now = Instant::now();
                let _ = task.remove_matching("expired", |h| h.expires <= now).await;
            }
            Event::OwnerGone(owner) => {
                let _ = task
                    .remove_matching("owner-gone", |h| {
                        h.mode != AcquireMode::Detached && h.owner == owner
                    })
                    .await;
            }
            Event::Peers => task.peers().await,
            Event::State => {
                let Some(live) = &task.live else { continue };
                let lost = match &*live.link.state.borrow() {
                    LinkState::Lost(why) => Some(why.clone()),
                    LinkState::Up => None,
                };
                if let Some(why) = lost {
                    task.end(&format!("lost: {why}")).await;
                }
            }
        }
    }
}

async fn owner_gone(holders: &mut [Holder]) -> OwnedUniqueName {
    poll_fn(|cx| {
        for holder in holders.iter_mut() {
            if let Some(watch) = &mut holder.owner_watch
                && let Poll::Ready(Some(_)) = watch.poll_next_unpin(cx)
            {
                return Poll::Ready(holder.owner.clone());
            }
        }
        Poll::Pending
    })
    .await
}
