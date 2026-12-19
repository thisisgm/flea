use super::*;

impl Connection {
    /// Makes what progress the input allows. False when stuck.
    pub(super) fn step(&mut self) -> bool {
        match std::mem::replace(&mut self.state, State::Closed) {
            State::Closed => false,
            State::Head => self.head(),
            State::Body {
                route,
                decoder,
                body,
            } => self.body(route, decoder, body),
            State::Prompting(ask) => {
                self.state = State::Prompting(ask);
                if self.eof {
                    self.events.push_back(Event::SetTimer(None));
                    self.events.push_back(Event::AskWithdrawn);
                    self.close();
                    return true;
                }
                // UP-8 pipelining isn't advertised, so nothing should arrive
                // while the prompt is up; cap whatever does.
                if self.input.len() > self.config.limits.max_buffered {
                    self.events.push_back(Event::SetTimer(None));
                    self.events.push_back(Event::AskWithdrawn);
                    self.fail(400);
                    return true;
                }
                false
            }
            state @ (State::CheckingDiscover(_) | State::CheckingAsk(_)) => {
                self.state = state;
                false
            }
            State::Upload(upload) => self.upload(upload),
            State::Finishing { body } => {
                self.state = State::Finishing { body };
                false
            }
            State::Draining(mut decoder) => {
                while !decoder.is_done() {
                    match decoder.decode(&self.input) {
                        Ok(step) if step.consumed > 0 => {
                            self.input.drain(..step.consumed);
                        }
                        Ok(_) if !self.eof => {
                            self.state = State::Draining(decoder);
                            return false;
                        }
                        _ => break,
                    }
                }
                self.events.push_back(Event::SetTimer(None));
                // Out of `step`'s `Closed` placeholder, or `close` would queue
                // nothing and the driver would wait out its idle timeout.
                self.state = State::Draining(decoder);
                self.close();
                true
            }
        }
    }

    pub(super) fn head(&mut self) -> bool {
        let limits = &self.config.limits;
        let (head, len) = match http::parse_request(&self.input, &limits.http) {
            Ok(Some(parsed)) => parsed,
            Ok(None) => {
                self.state = State::Head;
                if self.eof {
                    // A clean close between requests, or a truncated head.
                    if self.input.is_empty() {
                        self.close();
                    } else {
                        self.fail(400);
                    }
                    return true;
                }
                return false;
            }
            Err(e) => {
                self.fail(e.status());
                return true;
            }
        };
        self.input.drain(..len);
        self.route(head);
        true
    }

    pub(super) fn route(&mut self, head: RequestHead) {
        let limits = self.config.limits.clone();
        if head.method == "GET" || head.method == "HEAD" {
            // HTTP-5. A body would need draining; there's no reason for one.
            let keep_alive = head.body == http::BodyKind::Length(0);
            self.transmit(http::response(200, &[], b""));
            if keep_alive {
                self.state = State::Head;
            } else {
                self.close();
            }
            return;
        }
        if head.method != "POST" {
            self.fail(400);
            return;
        }
        let route = match head.target.as_str() {
            "/Discover" => {
                // HTTP-7: only on a fresh connection, so at most once.
                if self.slots.discover || self.slots.asked || self.slots.upload {
                    self.fail(400);
                    return;
                }
                Route::Discover
            }
            "/Ask" => {
                self.slots.discover = false;
                if self.slots.asked || self.slots.upload {
                    self.fail(400);
                    return;
                }
                self.slots.asked = true;
                Route::Ask
            }
            "/Upload" => {
                self.start_upload(head);
                return;
            }
            // HTTP-5: everything else, `/Hello` and `/Exchange` included.
            _ => {
                self.fail(400);
                return;
            }
        };
        match BodyDecoder::new(head.body, limits.plist.max_size as u64, &limits.http) {
            Ok(decoder) => {
                if head.expect_continue {
                    self.transmit(http::CONTINUE.to_vec());
                }
                self.state = State::Body {
                    route,
                    decoder,
                    body: Vec::new(),
                };
            }
            Err(e) => self.fail(e.status()),
        }
    }

    pub(super) fn body(
        &mut self,
        route: Route,
        mut decoder: BodyDecoder,
        mut body: Vec<u8>,
    ) -> bool {
        let mut progressed = false;
        while !decoder.is_done() {
            match decoder.decode(&self.input) {
                Ok(step) if step.consumed > 0 => {
                    body.extend_from_slice(&self.input[step.data]);
                    self.input.drain(..step.consumed);
                    progressed = true;
                }
                Ok(_) if self.eof => {
                    self.fail(400);
                    return true;
                }
                Ok(_) => {
                    self.state = State::Body {
                        route,
                        decoder,
                        body,
                    };
                    return progressed;
                }
                Err(e) => {
                    self.fail(e.status());
                    return true;
                }
            }
        }
        // An empty body counts as an empty dictionary.
        let value = if body.is_empty() {
            Ok(plist::Value::Dict(plist::Dict::new()))
        } else {
            plist::from_bytes(&body, &self.config.limits.plist)
        };
        let Ok(value) = value else {
            // SEC-6: XML, too deep, too big or malformed.
            self.fail(400);
            return true;
        };
        match route {
            Route::Discover => self.discover(&value),
            Route::Ask => self.ask(&value),
        }
        true
    }

    pub(super) fn discover(&mut self, value: &plist::Value) {
        let Ok(request) = DiscoverRequest::from_plist(value) else {
            self.fail(400);
            return;
        };
        self.slots.discover = true;
        if self.config.contacts_only {
            self.events
                .push_back(Event::VerifyContact(request.sender_record.clone()));
            self.state = State::CheckingDiscover(request);
        } else {
            self.respond_discover(request, true);
        }
    }

    fn respond_discover(&mut self, request: DiscoverRequest, allowed: bool) {
        use crate::proto::messages::{STATUS_CONTACT, STATUS_NOT_A_CONTACT};

        let status = if !allowed {
            STATUS_NOT_A_CONTACT
        } else if self.config.contacts_only {
            STATUS_CONTACT
        } else {
            STATUS_EVERYONE
        };
        let response = DiscoverResponse {
            status_code: Some(status),
            receiver_computer_name: allowed.then(|| self.config.computer_name.clone()),
            receiver_model_name: allowed.then(|| self.config.model_name.clone()),
            receiver_media_capabilities: allowed.then(|| self.config.media_capabilities.clone()),
            receiver_record: self.config.receiver_record.clone().filter(|_| allowed),
        };
        let body = plist::to_bytes(&response.to_plist());
        self.transmit(http::response(
            200,
            &[("Content-Type", "application/octet-stream")],
            &body,
        ));
        if allowed {
            self.events.push_back(Event::Discovered(request));
        }
        self.state = State::Head;
    }

    pub(super) fn ask(&mut self, value: &plist::Value) {
        let Ok(request) = AskRequest::from_plist(value) else {
            self.fail(400);
            return;
        };
        // ASK-5: every path is checked before anyone is asked about it, and
        // what's written must be what the prompt names: `FileBomPath` is
        // `./<FileName>`, or `./<folder>/<FileName>` for a regular file, as
        // Photos wraps each file of a multi-photo share. Extraction drops the
        // folder.
        if let Offer::Files(files) = &request.offer
            && files.iter().any(|f| {
                let (Ok(name), Ok(path)) =
                    (RelPath::file_name(&f.name), RelPath::parse(&f.bom_path))
                else {
                    return true;
                };
                name != path
                    && !(!f.is_directory
                        && path.components().len() == 2
                        && path.last() == name.last())
            })
        {
            self.fail(400);
            return;
        }
        if self.config.contacts_only {
            self.events
                .push_back(Event::VerifyContact(request.sender_record.clone()));
            self.state = State::CheckingAsk(request);
        } else {
            self.prompt(request);
        }
    }

    pub fn verified_contact(&mut self, allowed: bool) {
        match std::mem::replace(&mut self.state, State::Head) {
            State::CheckingDiscover(request) => self.respond_discover(request, allowed),
            State::CheckingAsk(request) if allowed => self.prompt(request),
            State::CheckingAsk(_) => self.fail(401),
            state => self.state = state,
        }
    }

    fn prompt(&mut self, request: AskRequest) {
        self.events.push_back(Event::Ask(request.clone()));
        self.events
            .push_back(Event::SetTimer(Some(self.config.ask_timeout)));
        self.state = State::Prompting(request);
    }
}
