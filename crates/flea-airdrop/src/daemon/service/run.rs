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
                let expiry = async {
                    match live.expires {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                };
                let owner_gone = async {
                    match &mut live.owner_gone {
                        Some(s) => s.next().await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    cmd = rx.recv() => Event::Cmd(cmd),
                    () = expiry => Event::Expired,
                    Some(signal) = owner_gone => {
                        match signal.args() {
                            Ok(a) if a.new_owner().is_none() => Event::OwnerGone,
                            _ => continue,
                        }
                    }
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
            Event::Expired => task.end("expired").await,
            Event::OwnerGone => task.end("owner-gone").await,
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
