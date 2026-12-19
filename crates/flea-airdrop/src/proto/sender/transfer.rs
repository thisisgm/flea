use super::*;

/// How a transfer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    /// The receiver said no, or didn't answer in time (ASK-1).
    Declined,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Transmit(Vec<u8>),
    /// Call [`Transfer::timeout`] after this long, replacing any earlier
    /// timer. `None` cancels it.
    SetTimer(Option<Duration>),
    /// The `/Ask` was accepted.
    Accepted,
    /// Send the upload: these head bytes, then the body, then call
    /// [`Transfer::upload_sent`].
    SendUpload(Vec<u8>),
    Done(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Asking,
    Uploading,
    AwaitingResult,
    Done,
}

/// One transfer, from ASKING on (section 8.1).
#[derive(Debug)]
pub struct Transfer {
    state: State,
    transfer_id: String,
    is_url: bool,
    upload: Option<(Compressor, u64)>,
    reader: ResponseReader,
    actions: VecDeque<Action>,
}

impl Transfer {
    /// Starts by sending the `/Ask`. `upload` is the compression and length
    /// of the body to upload once accepted, for a file share.
    pub fn new(
        config: &Config,
        transfer_id: &str,
        offer: &Offer,
        upload: Option<(Compressor, u64)>,
    ) -> Self {
        let is_url = matches!(offer, Offer::Urls(_));
        let actions = VecDeque::from([
            Action::Transmit(ask_request(config, transfer_id, offer)),
            Action::SetTimer(Some(config.ask_timeout)),
        ]);
        Transfer {
            state: State::Asking,
            transfer_id: transfer_id.into(),
            is_url,
            upload,
            reader: ResponseReader::new(),
            actions,
        }
    }

    pub fn poll(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    pub fn receive(&mut self, data: &[u8]) {
        if !matches!(
            self.state,
            State::Asking | State::Uploading | State::AwaitingResult
        ) {
            return;
        }
        match self.reader.receive(data) {
            Ok(Some(response)) => self.response(response),
            Ok(None) => {}
            Err(e) => self.finish(self.failure(e.to_string())),
        }
    }

    pub fn receive_eof(&mut self) {
        if matches!(self.state, State::Done) {
            return;
        }
        match self.reader.receive_eof() {
            Ok(response) => self.response(response),
            Err(e) => self.finish(self.failure(e.to_string())),
        }
    }

    pub fn timeout(&mut self) {
        match self.state {
            // ASK-2a: an unanswered `/Ask` is a decline.
            State::Asking => self.finish(Outcome::Declined),
            State::Uploading | State::AwaitingResult => {
                self.finish(Outcome::Failed("timed out".into()))
            }
            _ => {}
        }
    }

    /// The whole upload body has been written.
    pub fn upload_sent(&mut self) {
        if self.state == State::Uploading {
            self.state = State::AwaitingResult;
            self.actions
                .push_back(Action::SetTimer(Some(UPLOAD_RESPONSE_TIMEOUT)));
        }
    }

    /// A failure while asking is a decline, whatever caused it (ASK-1).
    pub(super) fn failure(&self, reason: String) -> Outcome {
        if self.state == State::Asking {
            Outcome::Declined
        } else {
            Outcome::Failed(reason)
        }
    }

    pub(super) fn response(&mut self, response: Response) {
        match self.state {
            State::Asking if response.status == 200 => {
                self.actions.push_back(Action::SetTimer(None));
                self.actions.push_back(Action::Accepted);
                if self.is_url {
                    // ASK-4: a URL share is done once accepted.
                    self.finish(Outcome::Delivered);
                } else {
                    let (compressor, len) = self.upload.expect("a file share has an upload");
                    self.state = State::Uploading;
                    self.actions.push_back(Action::SendUpload(upload_head(
                        &self.transfer_id,
                        compressor,
                        len,
                    )));
                }
            }
            State::Asking => self.finish(Outcome::Declined),
            // A receiver may answer before the body is all sent, typically
            // to refuse it.
            State::Uploading | State::AwaitingResult if response.status == 200 => {
                self.finish(Outcome::Delivered)
            }
            State::Uploading | State::AwaitingResult => self.finish(Outcome::Failed(format!(
                "upload refused with {}",
                response.status
            ))),
            _ => {}
        }
    }

    pub(super) fn finish(&mut self, outcome: Outcome) {
        self.state = State::Done;
        self.actions.push_back(Action::SetTimer(None));
        self.actions.push_back(Action::Done(outcome));
    }
}
