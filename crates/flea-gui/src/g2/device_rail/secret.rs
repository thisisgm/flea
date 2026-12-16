//! A passphrase buffer that never reallocates its bytes into freed memory and zeroes them on every exit.
use std::fmt;

const RECOVERY_KEY_DIGITS: usize = 48;
const RECOVERY_KEY_GROUP: usize = 6;

/// Bytes that are wiped on clear, on growth and on drop, and never printed.
#[derive(Default)]
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new() -> Self {
        Self(Vec::with_capacity(256))
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut secret = Self::new();
        secret.extend(bytes);
        secret
    }

    pub fn push_str(&mut self, text: &str) {
        self.extend(text.as_bytes());
    }

    fn extend(&mut self, bytes: &[u8]) {
        if self.0.len() + bytes.len() > self.0.capacity() {
            let mut grown = Vec::with_capacity((self.0.len() + bytes.len()).max(256) * 2);
            grown.extend_from_slice(&self.0);
            wipe(&mut self.0);
            self.0 = grown;
        }
        self.0.extend_from_slice(bytes);
    }

    /// Removes the last character, wiping its bytes.
    pub fn pop(&mut self) {
        let text = std::str::from_utf8(&self.0).unwrap_or("");
        let cut = text.char_indices().last().map_or(0, |(at, _)| at);
        self.0[cut..].fill(0);
        std::hint::black_box(&self.0);
        self.0.truncate(cut);
    }

    pub fn clear(&mut self) {
        wipe(&mut self.0);
    }

    /// Moves the bytes out, leaving this buffer empty.
    pub fn take(&mut self) -> Secret {
        std::mem::replace(self, Secret::new())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The character count, which is all a mask may draw.
    pub fn chars(&self) -> usize {
        std::str::from_utf8(&self.0).map_or(self.0.len(), |t| t.chars().count())
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// Sample input: `111111 222222 333333 444444 555555 666666 777777 888888`, or the 48 digits bare or dashed.
    /// A BitLocker recovery key goes to cryptsetup as dashed groups of six; any other secret or container is unchanged.
    pub fn for_container(self, crypto: &str) -> Secret {
        let separator = |b: &u8| *b == b'-' || b.is_ascii_whitespace();
        let digits = self.0.iter().filter(|b| b.is_ascii_digit()).count();
        let key = self.0.iter().all(|b| b.is_ascii_digit() || separator(b));
        if crypto != "BitLocker" || !key || digits != RECOVERY_KEY_DIGITS {
            return self;
        }
        let mut grouped = Secret::new();
        for (at, digit) in self.0.iter().filter(|b| b.is_ascii_digit()).enumerate() {
            if at > 0 && at % RECOVERY_KEY_GROUP == 0 {
                grouped.extend(b"-");
            }
            grouped.extend(std::slice::from_ref(digit));
        }
        grouped
    }
}

fn wipe(bytes: &mut Vec<u8>) {
    bytes.fill(0);
    std::hint::black_box(&*bytes);
    bytes.clear();
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret({} bytes)", self.0.len())
    }
}
