use std::path::PathBuf;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    Available {
        version: String,
        notes: String,
        switch: bool,
    },
    Downloading {
        percent: u8,
    },
    Downloaded {
        path: PathBuf,
        sha256: String,
    },
    Installing,
    RestartRequired,
    Error {
        message: String,
        can_retry: bool,
    },
}

#[derive(Debug)]
pub enum Event {
    Check,
    NoUpdate,
    Offer {
        version: String,
        notes: String,
        switch: bool,
    },
    Download,
    Progress(u8),
    Verified {
        path: PathBuf,
        sha256: String,
    },
    Install,
    Delegate,
    Installed,
    HandedOff,
    Fail {
        message: String,
        can_retry: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidTransition;

impl State {
    pub fn transition(&self, event: Event) -> Result<Self, InvalidTransition> {
        use Event as E;
        use State as S;
        let next = match (self, event) {
            (
                S::Idle
                | S::Available { .. }
                | S::Error {
                    can_retry: true, ..
                },
                E::Check,
            ) => S::Checking,
            (S::Checking, E::NoUpdate) => S::Idle,
            (
                S::Checking,
                E::Offer {
                    version,
                    notes,
                    switch,
                },
            ) => S::Available {
                version,
                notes,
                switch,
            },
            (S::Available { .. }, E::Download) => S::Downloading { percent: 0 },
            (S::Downloading { percent }, E::Progress(next)) if next >= *percent && next <= 100 => {
                S::Downloading { percent: next }
            }
            (S::Downloading { .. }, E::Verified { path, sha256 }) => S::Downloaded { path, sha256 },
            (S::Available { .. } | S::Downloaded { .. }, E::Install)
            | (S::Checking, E::Delegate) => S::Installing,
            (S::Installing, E::Installed) => S::RestartRequired,
            (S::Installing, E::HandedOff) => S::Idle,
            (
                S::Checking
                | S::Available { .. }
                | S::Downloading { .. }
                | S::Downloaded { .. }
                | S::Installing,
                E::Fail { message, can_retry },
            ) => S::Error { message, can_retry },
            _ => return Err(InvalidTransition),
        };
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_machine_reaches_restart_only_after_install() {
        let mut state = State::default();
        for event in [
            Event::Check,
            Event::Offer {
                version: "0.4.3".into(),
                notes: "Stable".into(),
                switch: true,
            },
            Event::Download,
            Event::Progress(40),
            Event::Progress(100),
            Event::Verified {
                path: "/cache/flea".into(),
                sha256: "digest".into(),
            },
            Event::Install,
            Event::Installed,
        ] {
            assert!(state.transition(Event::Installed).is_err() || state == State::Installing);
            state = state.transition(event).unwrap();
        }
        assert_eq!(state, State::RestartRequired);
        assert_eq!(state.transition(Event::Check), Err(InvalidTransition));
    }

    #[test]
    fn update_machine_rejects_invalid_progress_and_only_retries_retryable_errors() {
        let downloading = State::Downloading { percent: 60 };
        assert_eq!(
            downloading.transition(Event::Progress(30)),
            Err(InvalidTransition)
        );
        assert_eq!(
            downloading.transition(Event::Progress(101)),
            Err(InvalidTransition)
        );
        assert_eq!(
            downloading.transition(Event::Install),
            Err(InvalidTransition)
        );
        for can_retry in [true, false] {
            let error = downloading
                .transition(Event::Fail {
                    message: "offline".into(),
                    can_retry,
                })
                .unwrap();
            assert_eq!(error.transition(Event::Check).is_ok(), can_retry);
        }
        assert_eq!(State::Checking.transition(Event::NoUpdate), Ok(State::Idle));
        assert_eq!(
            State::Installing.transition(Event::HandedOff),
            Ok(State::Idle)
        );
    }
}
