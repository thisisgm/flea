use flea::ui_logic_file_search::{Mode, Session as SearchSession};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Generation(u64);

impl Generation {
    pub const ZERO: Self = Self(0);

    pub const fn from_wire(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(super) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

#[derive(Clone, Copy, Default)]
enum SwapPhase {
    #[default]
    Idle,
    Leaving,
    Opened,
    // One query can receive several listed/rows pairs, plus viewport replies between them.
    Receiving,
}

#[derive(Default)]
pub struct Session {
    phase: SwapPhase,
    generation: Generation,
    opened_generation: Generation,
    pub query: String,
}

impl Session {
    pub(crate) fn from_search(session: &SearchSession) -> Self {
        let generation = Generation::from_wire(session.r#gen);
        let opened_generation = Generation::from_wire(session.opened_gen);
        debug_assert!(opened_generation <= generation);
        let phase = match (session.mode, session.leaving) {
            (Mode::Off, _) => SwapPhase::Idle,
            (_, true) => SwapPhase::Leaving,
            _ if opened_generation < generation => SwapPhase::Receiving,
            _ => SwapPhase::Opened,
        };
        Self {
            phase,
            generation,
            opened_generation: opened_generation.min(generation),
            query: session.query.clone(),
        }
    }

    pub fn generation(&self) -> Generation {
        debug_assert!(self.opened_generation <= self.generation);
        self.generation
    }

    #[cfg(test)]
    pub(super) fn opened_generation(&self) -> Generation {
        self.opened_generation
    }

    pub fn open(&self) -> bool {
        !matches!(self.phase, SwapPhase::Idle)
    }

    #[cfg(test)]
    pub(crate) fn leaving(&self) -> bool {
        matches!(self.phase, SwapPhase::Leaving)
    }

    pub(crate) fn leave(&mut self) {
        if self.open() {
            self.phase = SwapPhase::Leaving;
        }
    }

    pub fn drops(&self, generation: Generation) -> bool {
        generation != Generation::ZERO
            && (!matches!(self.phase, SwapPhase::Receiving) || generation != self.generation)
    }
}
