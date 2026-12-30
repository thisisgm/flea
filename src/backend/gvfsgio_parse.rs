// Output parser for gio copy/move progress lines, overwrite prompts, and stderr cleanup.
use std::io;

pub(super) enum Output<'a> {
    Status(OutParser<'a>),
    Bytes(&'a mut dyn FnMut(&[u8]) -> io::Result<()>),
}

impl Output<'_> {
    pub(super) fn status(progress: Option<(u64, &mut dyn FnMut(u64))>) -> Output<'_> {
        Output::Status(OutParser { progress, last_done: 0, line: Vec::new(), occupied: false })
    }

    pub(super) fn feed(&mut self, chunk: &[u8]) -> io::Result<()> {
        match self {
            Self::Status(parser) => {
                parser.feed(chunk);
                Ok(())
            }
            Self::Bytes(write) => write(chunk),
        }
    }

    pub(super) fn occupied(self) -> bool {
        match self {
            Self::Status(mut parser) => {
                if parser.progress.is_some() {
                    parser.flush_line();
                }
                parser.occupied
            }
            Self::Bytes(_) => false,
        }
    }
}

pub(super) struct OutParser<'a> {
    pub progress: Option<(u64, &'a mut dyn FnMut(u64))>,
    pub last_done: u64,
    pub line: Vec<u8>,
    pub occupied: bool,
}

impl OutParser<'_> {
    pub(super) fn feed(&mut self, chunk: &[u8]) {
        if self.progress.is_none() {
            self.occupied |= !chunk.is_empty();
            return;
        }
        for &byte in chunk {
            if byte == b'\r' || byte == b'\n' {
                self.flush_line();
            } else if self.line.len() < 4096 {
                self.line.push(byte);
            }
        }
    }

    pub(super) fn flush_line(&mut self) {
        if self.line.is_empty() {
            return;
        }
        let raw = String::from_utf8_lossy(&self.line);
        let mut text = raw.as_ref();
        while let Some(rest) = text.strip_prefix("\x1b[") {
            let end = rest
                .bytes()
                .position(|b| b.is_ascii_alphabetic())
                .map_or(rest.len(), |p| p + 1);
            text = &rest[end..];
        }
        let text = text.trim();
        if !text.is_empty() {
            if let Some(bytes) = parse_progress(text) {
                if let Some((total, cb)) = self.progress.as_mut() {
                    let next = bytes.min(total.saturating_sub(1));
                    if next > self.last_done {
                        self.last_done = next;
                        cb(next);
                    }
                }
            } else if text.contains("overwrite") || !text.starts_with("Transferred") {
                self.occupied = true;
            }
        }
        self.line.clear();
    }
}

// Sample input: "Transferred 32.8?kB out of 5.2?MB (32.8?kB/s)" -> Some(32_800).
pub(in super::super) fn parse_progress(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("Transferred ")?;
    let num_end = rest
        .bytes()
        .position(|b| !(b.is_ascii_digit() || b == b'.'))
        .unwrap_or(rest.len());
    let value: f64 = rest.get(..num_end)?.parse().ok()?;
    let after_num = rest[num_end..].trim_start_matches([' ', '?', '\u{00a0}']);
    let unit_end = after_num
        .bytes()
        .position(|b| !b.is_ascii_alphabetic())
        .unwrap_or(after_num.len());
    let mult: f64 = match &after_num[..unit_end] {
        "byte" | "bytes" | "B" => 1.0,
        "kB" | "KB" => 1_000.0,
        "KiB" => 1_024.0,
        "MB" => 1_000_000.0,
        "MiB" => 1_048_576.0,
        "GB" => 1_000_000_000.0,
        "GiB" => 1_073_741_824.0,
        "TB" => 1_000_000_000_000.0,
        "TiB" => 1_099_511_627_776.0,
        _ => return None,
    };
    let scaled = value * mult;
    (scaled.is_finite() && scaled >= 0.0).then_some(scaled.round() as u64)
}

// Sample input: "gio: file:///proc/9/fd/4: No space left on device\n" -> "No space left on device".
pub(in super::super) fn clean_gio_error(stderr: &str) -> String {
    let trimmed = stderr.trim();
    let Some(rest) = trimmed.strip_prefix("gio: ") else {
        return trimmed.to_string();
    };
    if let Some((_, detail)) = rest.split_once(": ") {
        let detail = detail.trim();
        if !detail.is_empty() {
            return detail.to_string();
        }
    }
    rest.to_string()
}
