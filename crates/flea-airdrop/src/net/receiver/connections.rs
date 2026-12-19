use super::*;

/// The request or status line, for the debug log. The peer's bytes, so
/// escaped (SEC-4).
fn first_line(bytes: &[u8]) -> String {
    let line = bytes
        .split(|&b| b == b'\r' || b == b'\n')
        .next()
        .unwrap_or_default();
    format!(
        "{:?}",
        String::from_utf8_lossy(&line[..line.len().min(200)])
    )
}

pub(super) struct Task {
    pub(super) acceptor: TlsAcceptor,
    pub(super) options: Arc<Options>,
    pub(super) config: Arc<Config>,
    pub(super) events: mpsc::Sender<ReceiverEvent>,
    pub(super) ids: Arc<AtomicU64>,
    pub(super) peer: SocketAddrV6,
}

impl Task {
    pub(super) async fn run(self, stream: TcpStream, held: &Held) -> io::Result<()> {
        stream.set_nodelay(true)?;
        let mut tls = timeout(HANDSHAKE_TIMEOUT, self.acceptor.accept(stream))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
        let account = tls
            .get_ref()
            .1
            .peer_certificates()
            .and_then(|chain| chain.first())
            .and_then(|cert| crate::identity::apple::account(cert.as_ref()))
            .map(str::to_owned);
        let mut verified = false;
        let mut conn = Connection::new(self.config.clone());
        let mut buf = vec![0; 64 << 10];
        let mut timer: Option<Instant> = None;
        let idle_timeout = self.options.idle_timeout;
        let mut idle = Instant::now() + idle_timeout;
        let mut answer: Option<oneshot::Receiver<Answer>> = None;
        let mut staging: Option<Staging> = None;
        let mut id = 0;
        let mut files_offered = false;
        let mut upload_pending = false;
        let mut bytes_written = 0;
        let mut total_bytes = None;
        let mut file = String::new();
        let mut last_progress = Instant::now();
        let mut eof = false;
        // Upload bytes in the current rate window, and when it ends.
        let mut window = (0u64, Instant::now() + RATE_WINDOW);
        loop {
            while let Some(event) = conn.poll() {
                match event {
                    Event::Transmit(bytes) => {
                        if bytes.starts_with(b"HTTP/") {
                            tracing::debug!(peer = %self.peer, "-> {}", first_line(&bytes));
                            held.update(|s| s.progress = Instant::now());
                        }
                        // Flushed: tokio-rustls may hold a record back
                        // when the socket is busy, and the peer would wait
                        // on it for good.
                        let written = timeout(idle_timeout, async {
                            tls.write_all(&bytes).await?;
                            tls.flush().await
                        })
                        .await
                        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
                        if let Err(e) = written {
                            drop(staging.take());
                            self.interrupted(id, upload_pending, &e).await;
                            return Err(e);
                        }
                    }
                    Event::SetTimer(after) => timer = after.map(|d| Instant::now() + d),
                    Event::Discovered(request) => {
                        let _ = self.events.try_send(ReceiverEvent::Discovered {
                            peer: self.peer,
                            request,
                        });
                    }
                    Event::VerifyContact(record) => {
                        if let (Some(account), Some(raw)) = (&account, record) {
                            let record = crate::identity::apple::verify(&raw).await.ok();
                            verified = crate::identity::is_contact(
                                record.as_ref(),
                                Some(account),
                                &self.options.known_senders,
                            );
                        }
                        conn.verified_contact(verified);
                    }
                    Event::Ask(ask) => {
                        files_offered = matches!(&ask.offer, Offer::Files(_));
                        if let Offer::Files(files) = &ask.offer {
                            total_bytes = files
                                .iter()
                                .try_fold(0u64, |total, file| total.checked_add(file.size?));
                        }
                        tracing::debug!(
                            peer = %self.peer,
                            transfer_type = ?ask.transfer_type,
                            "/Ask {}",
                            ask.described
                        );
                        if ask.transfer_type.as_deref() == Some("links")
                            && matches!(ask.offer, Offer::Files(_))
                        {
                            tracing::warn!(
                                peer = %self.peer,
                                "a link offered as a file: Apple senders don't upload it to a \
                                 receiver without SUPPORTS_URL (MDNS-5)"
                            );
                        }
                        id = self.ids.fetch_add(1, Ordering::Relaxed);
                        held.update(|s| s.busy = true);
                        let (reply, rx) = oneshot::channel();
                        answer = Some(rx);
                        let request = Request {
                            id,
                            peer: self.peer,
                            ask,
                            contact_verified: verified,
                            reply,
                        };
                        // Nobody listening, or too busy: the prompt goes
                        // unanswered and times out as a decline.
                        let _ = self.events.try_send(ReceiverEvent::Request(request));
                    }
                    Event::AskWithdrawn => {
                        answer = None;
                        held.update(|s| s.busy = false);
                        let _ = self.events.try_send(ReceiverEvent::Withdrawn { id });
                    }
                    Event::Urls(urls) => {
                        let _ = self.events.send(ReceiverEvent::Urls { id, urls }).await;
                    }
                    Event::UploadStarted => match Staging::new(&self.options.destination).await {
                        Ok(s) => {
                            staging = Some(s);
                            window = (0, Instant::now() + RATE_WINDOW);
                        }
                        Err(e) => return self.fail(&mut tls, id, e).await,
                    },
                    Event::CreateDir(path) => {
                        if let Err(e) = current_staging(&mut staging)?.create_dir(&path).await {
                            return self.fail(&mut tls, id, e).await;
                        }
                    }
                    Event::CreateFile(path) => {
                        file = path.to_string();
                        if let Err(e) = current_staging(&mut staging)?.create_file(&path).await {
                            return self.fail(&mut tls, id, e).await;
                        }
                    }
                    Event::Data(data) => {
                        if let Err(e) = current_staging(&mut staging)?.write(&data).await {
                            return self.fail(&mut tls, id, e).await;
                        }
                        bytes_written += data.len() as u64;
                        if last_progress.elapsed() >= Duration::from_millis(100)
                            || total_bytes == Some(bytes_written)
                        {
                            let _ = self.events.try_send(ReceiverEvent::Progress {
                                id,
                                bytes: bytes_written,
                                total_bytes,
                                file: file.clone(),
                            });
                            last_progress = Instant::now();
                        }
                    }
                    Event::EndFile => {
                        if let Err(e) = current_staging(&mut staging)?.end_file().await {
                            return self.fail(&mut tls, id, e).await;
                        }
                    }
                    Event::UploadComplete => {
                        upload_pending = false;
                        held.update(|s| s.busy = false);
                        let result = staging.take().ok_or_else(staging_missing)?.finish().await;
                        conn.finish_upload(result.as_ref().map(|_| ()).map_err(|e| e.to_string()));
                        let event = match result {
                            Ok(paths) => ReceiverEvent::Received { id, paths },
                            Err(e) => ReceiverEvent::Failed {
                                id,
                                reason: e.to_string(),
                            },
                        };
                        let _ = self.events.send(event).await;
                    }
                    Event::UploadFailed(reason) => {
                        upload_pending = false;
                        // Dropping staging removes it and everything in it.
                        staging = None;
                        held.update(|s| s.busy = false);
                        let _ = self.events.send(ReceiverEvent::Failed { id, reason }).await;
                    }
                    Event::Close => {
                        drop(staging.take());
                        self.interrupted(
                            id,
                            upload_pending,
                            &io::Error::other("Connection closed before the upload completed."),
                        )
                        .await;
                        let _ = timeout(idle_timeout, tls.shutdown()).await;
                        return Ok(());
                    }
                }
            }
            let prompting = answer.is_some();
            tokio::select! {
                read = tls.read(&mut buf), if !eof => {
                    match read {
                        Ok(0) => {
                            tracing::debug!(peer = %self.peer, "<- end of stream");
                            eof = true;
                            conn.receive_eof();
                        }
                        Ok(n) => {
                            if buf[..n].starts_with(b"POST ") || buf[..n].starts_with(b"GET ") {
                                tracing::debug!(peer = %self.peer, "<- {}", first_line(&buf[..n]));
                            }
                            let now = Instant::now();
                            idle = now + idle_timeout;
                            if staging.is_some() {
                                window.0 += n as u64;
                                if now >= window.1 {
                                    if window.0 < MIN_UPLOAD_BYTES {
                                        let e = io::Error::new(io::ErrorKind::TimedOut, "upload too slow");
                                        return self.fail(&mut tls, id, e).await;
                                    }
                                    window = (0, now + RATE_WINDOW);
                                }
                            }
                            conn.receive(&buf[..n]);
                        }
                        // A reset or TLS error ends the connection, and with
                        // it any prompt or upload.
                        Err(e) => {
                            if prompting {
                                let _ = self.events.try_send(ReceiverEvent::Withdrawn { id });
                            }
                            drop(staging.take());
                            self.interrupted(id, upload_pending, &e).await;
                            return Err(e);
                        }
                    }
                }
                () = sleep_until(timer.unwrap_or(idle)), if timer.is_some() => {
                    timer = None;
                    if answer.take().is_some() {
                        held.update(|s| s.busy = false);
                        let _ = self.events.try_send(ReceiverEvent::Withdrawn { id });
                    }
                    conn.timeout();
                }
                () = sleep_until(idle), if !prompting && timer.is_none() => {
                    let e = io::Error::new(io::ErrorKind::TimedOut, "Upload or connection timed out waiting for data.");
                    drop(staging.take());
                    self.interrupted(id, upload_pending, &e).await;
                    return Err(e);
                }
                reply = async {
                    match &mut answer {
                        Some(answer) => answer.await.unwrap_or(Answer::Decline),
                        None => std::future::pending().await,
                    }
                } => {
                    answer = None;

                    if reply == Answer::Decline {
                        held.update(|s| s.busy = false);
                    }
                    upload_pending = files_offered && reply == Answer::Accept;
                    conn.answer(reply);
                    // The prompt's time doesn't count: the sender gets the
                    // whole idle time for its `/Upload`.
                    idle = Instant::now() + idle_timeout;
                }
            }
        }
    }

    async fn interrupted(&self, id: u64, upload_pending: bool, error: &io::Error) {
        if upload_pending {
            let _ = self
                .events
                .send(ReceiverEvent::Failed {
                    id,
                    reason: error.to_string(),
                })
                .await;
        }
    }

    pub(super) async fn fail<S: AsyncWriteExt + Unpin>(
        &self,
        tls: &mut S,
        id: u64,
        e: io::Error,
    ) -> io::Result<()> {
        self.interrupted(id, true, &e).await;
        let _ = timeout(self.options.idle_timeout, async {
            tls.write_all(&crate::proto::http::response(
                500,
                &[("Connection", "close")],
                b"",
            ))
            .await?;
            tls.flush().await?;
            tls.shutdown().await
        })
        .await;
        Err(e)
    }
}

fn current_staging(staging: &mut Option<Staging>) -> io::Result<&mut Staging> {
    staging.as_mut().ok_or_else(staging_missing)
}

fn staging_missing() -> io::Error {
    io::Error::other("The upload has no staging directory.")
}
