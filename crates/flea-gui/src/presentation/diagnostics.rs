use std::{
    fmt,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub(super) enum Diagnostics {
    #[default]
    Live,
    Pending(Arc<Mutex<Option<Vec<String>>>>),
}

impl Diagnostics {
    pub(super) fn pending() -> Self {
        Self::Pending(Arc::new(Mutex::new(Some(Vec::new()))))
    }

    pub(super) fn report(&self, message: fmt::Arguments<'_>) {
        if let Self::Pending(pending) = self {
            if let Some(messages) = &mut *pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
            {
                messages.push(message.to_string());
                return;
            }
        }
        eprintln!("{message}");
    }

    pub(super) fn publish(&self) {
        if let Self::Pending(pending) = self {
            let mut pending = pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for message in pending.take().into_iter().flatten() {
                eprintln!("{message}");
            }
        }
    }

    pub(super) fn presentation(&self, what: &str, error: impl fmt::Display) {
        self.report(format_args!("flea-gui: presentation {what}: {error}"));
    }
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
