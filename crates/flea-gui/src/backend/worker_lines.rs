const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Lines {
    bytes: Vec<u8>,
    discarding: bool,
}

impl Lines {
    pub(super) fn push(&mut self, chunk: &[u8], eof: bool, mut emit: impl FnMut(Option<&[u8]>)) {
        for piece in chunk.split_inclusive(|&byte| byte == b'\n') {
            let body = piece.strip_suffix(b"\n");
            let bytes = body.unwrap_or(piece);
            if !self.discarding {
                if self.bytes.len() + bytes.len() > MAX_LINE_BYTES {
                    self.bytes.clear();
                    self.discarding = true;
                    emit(None);
                } else {
                    let needed = self.bytes.len() + bytes.len();
                    if needed > self.bytes.capacity() {
                        let capacity = (self.bytes.capacity() * 2).max(needed).min(MAX_LINE_BYTES);
                        self.bytes.reserve_exact(capacity - self.bytes.len());
                    }
                    self.bytes.extend_from_slice(bytes);
                }
            }
            if body.is_some() {
                if !self.discarding {
                    emit(Some(self.bytes.strip_suffix(b"\r").unwrap_or(&self.bytes)));
                    self.bytes.clear();
                }
                self.discarding = false;
            }
        }
        if eof && !self.bytes.is_empty() {
            emit(Some(&self.bytes));
            self.bytes.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomicity_oversized_backend_line_recovers_at_next_delimiter() {
        let mut lines = Lines::default();
        let mut rejected = 0;
        let block = [b'x'; 16 * 1024];
        for _ in 0..MAX_LINE_BYTES / block.len() + 4 {
            lines.push(&block, false, |event| {
                assert!(event.is_none());
                rejected += 1;
            });
            assert!(lines.bytes.capacity() <= MAX_LINE_BYTES);
        }
        assert_eq!(rejected, 1);
        let mut events = Vec::new();
        lines.push(b"discard\n{}\r\nlast", false, |line| {
            events.push(line.map(<[u8]>::to_vec));
        });
        lines.push(b"", true, |line| events.push(line.map(<[u8]>::to_vec)));
        assert_eq!(events, [Some(b"{}".to_vec()), Some(b"last".to_vec())]);
    }
}
