//! The passphrase field's model: typed bytes held as a secret, and a mask drawn from a count alone.
use super::secret::Secret;

#[derive(Default)]
pub struct Field {
    pub(super) text: Secret,
    pub(crate) entry: crate::path::entry::Entry,
    /// The submitted length, kept so the dots draw after the bytes have gone to the child.
    pub held_mask: usize,
    pub error: bool,
    /// The eye is held: the field draws the typed bytes instead of their mask.
    pub revealed: bool,
}

impl Field {
    pub fn type_text(&mut self, text: &str) {
        self.held_mask = 0;
        if !self.entry.editing {
            self.begin();
        }
        super::private_entry::replace(&mut self.entry, &mut self.text, None, text, false);
    }

    pub fn backspace(&mut self) {
        self.erase(false);
    }

    /// Backspace or Delete; held dots stand for bytes already handed to the child, so either clears them whole.
    pub fn erase(&mut self, forward: bool) -> bool {
        if self.text.is_empty() && self.held_mask > 0 {
            self.held_mask = 0;
            return true;
        }
        if !self.entry.editing {
            self.begin();
        }
        super::private_entry::erase(&mut self.entry, &mut self.text, forward)
    }

    pub fn clear(&mut self) {
        self.revealed = false;
        self.entry.close();
        self.text.clear();
        self.held_mask = 0;
    }

    /// Moves the typed bytes out, keeping only their length for the dots.
    pub fn take(&mut self) -> Secret {
        self.revealed = false;
        self.entry.close();
        self.held_mask = self.text.chars();
        self.text.take()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// How many dots to draw.
    pub fn dots(&self) -> usize {
        if self.text.is_empty() {
            self.held_mask
        } else {
            self.text.chars()
        }
    }

    pub fn masked(&self) -> bool {
        !self.text.is_empty() || self.held_mask > 0
    }

    /// The typed text while the eye is held; the mask has the same byte length, so the entry's offsets hold.
    pub fn shown(&self) -> Option<&str> {
        self.revealed
            .then(|| std::str::from_utf8(self.text.expose()).unwrap_or(""))
    }
}

impl Field {
    pub(crate) fn begin(&mut self) {
        super::private_entry::begin(&mut self.entry, &self.text);
        self.entry.move_to(self.entry.text.len());
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("text", &self.text)
            .field("held_mask", &self.held_mask)
            .field("error", &self.error)
            .field("revealed", &self.revealed)
            .finish()
    }
}
