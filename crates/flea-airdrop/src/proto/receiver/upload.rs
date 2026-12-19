use super::*;

impl Connection {
    pub(super) fn start_upload(&mut self, head: RequestHead) {
        // UP-6: only after an accepted `/Ask` on this connection, once.
        let Some(Offer::Files(files)) = self.slots.ask.as_ref().map(|a| &a.offer) else {
            self.fail(400);
            return;
        };
        if self.slots.upload {
            self.fail(400);
            return;
        }
        // UP-1, UP-4.
        let Some(kind) = head
            .headers
            .get("content-type")
            .and_then(Compressor::from_content_type)
        else {
            self.fail(406);
            return;
        };
        // UP-9: an iOS 18 `/Ask` names the upload that belongs to it.
        let ask = self.slots.ask.as_ref().unwrap();
        if let Some(id) = &ask.transfer_id {
            match head.headers.get("transferid") {
                Some(header) if header.eq_ignore_ascii_case(id) => {}
                _ => {
                    self.fail(400);
                    return;
                }
            }
        }
        let allowed = files
            .iter()
            .map(|f| Allowed {
                path: RelPath::parse(&f.bom_path).expect("checked in ask()"),
                is_directory: f.is_directory,
                size: f.size,
            })
            .collect();
        let config = self.config.clone();
        let limits = &config.limits;
        let decoder = match BodyDecoder::new(head.body, limits.max_upload_body, &limits.http) {
            Ok(decoder) => decoder,
            Err(e) => {
                self.fail(if e == http::Error::BodyTooLarge {
                    413
                } else {
                    e.status()
                });
                return;
            }
        };
        self.slots.upload = true;
        // UP-3.
        if head.expect_continue {
            self.transmit(http::CONTINUE.to_vec());
        }
        self.events.push_back(Event::UploadStarted);
        let unpacker = Unpacker::new(
            kind,
            Rules::new(allowed, limits.extract),
            &limits.extract,
            limits.max_dvzip_chunk,
        );
        self.state = State::Upload(Box::new(Upload {
            decoder,
            unpacker,
            pending: Vec::new(),
            pending_pos: 0,
        }));
    }

    pub(super) fn upload(&mut self, mut up: Box<Upload>) -> bool {
        loop {
            let step = up.unpacker.next(&up.pending[up.pending_pos..]);
            let (n, step) = match step {
                Ok(step) => step,
                Err(e) => {
                    self.upload_failed(UploadError::Archive(e));
                    return true;
                }
            };
            up.pending_pos += n;
            if let Some(step) = step {
                let event = match step {
                    Unpacked::Dir(path) => Event::CreateDir(path),
                    Unpacked::File(path) => Event::CreateFile(path),
                    Unpacked::Data(data) => Event::Data(data),
                    Unpacked::EndFile => Event::EndFile,
                    // UP-11: done at the archive's trailer, whether or not the
                    // body's own end has arrived.
                    Unpacked::Complete => {
                        self.events.push_back(Event::UploadComplete);
                        let body = (!up.decoder.is_done()).then_some(up.decoder);
                        self.state = State::Finishing { body };
                        return true;
                    }
                };
                self.events.push_back(event);
                self.state = State::Upload(up);
                return true;
            }
            // The unpacker wants more of the body.
            if up.decoder.is_done() {
                match up.unpacker.finish() {
                    Ok(()) => {
                        self.events.push_back(Event::UploadComplete);
                        self.state = State::Finishing { body: None };
                    }
                    Err(e) => self.upload_failed(UploadError::Archive(e)),
                }
                return true;
            }
            match up.decoder.decode(&self.input) {
                Ok(s) if s.consumed > 0 => {
                    up.pending.clear();
                    up.pending.extend_from_slice(&self.input[s.data]);
                    up.pending_pos = 0;
                    self.input.drain(..s.consumed);
                }
                Ok(_) if self.eof => {
                    self.upload_failed(UploadError::Http(http::Error::Truncated));
                    return true;
                }
                Ok(_) => {
                    self.state = State::Upload(up);
                    return false;
                }
                Err(e) => {
                    self.upload_failed(UploadError::Http(e));
                    return true;
                }
            }
        }
    }

    pub(super) fn upload_failed(&mut self, error: UploadError) {
        let status = match &error {
            UploadError::Http(http::Error::BodyTooLarge)
            | UploadError::Archive(archive::Error::Extract(extract::Error::TooLarge)) => 413,
            UploadError::Http(e) => e.status(),
            UploadError::Archive(_) => 400,
        };
        self.events
            .push_back(Event::UploadFailed(error.to_string()));
        self.fail(status);
    }
}
