// Bound the temporary allocation for a normal reply.
const RETAINED_LINE_BYTES: usize = 64 * 1024;
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
// One path-list reply can carry the selection from a million-row listing.
const MAX_BULK_LINE_BYTES: usize = 256 * 1024 * 1024;
const BULK_PREFIXES: [&[u8]; 10] = [
    br#"{"t":"paths","#,
    br#"{"t":"roots","#,
    br#"{"t":"transferdone","#,
    br#"{"t":"menuaction","#,
    br#"{"t":"trashed","#,
    br#"{"t":"filtered","#,
    br#"{"t":"fatnames","#,
    br#"{"t":"trashbrowse","#,
    br#"{"t":"picker","#,
    br#"{"t":"devs","#,
];

/// Frames backend stdout and reports each oversized reply once.
#[derive(Default)]
pub struct Lines {
    bytes: Vec<u8>,
    discarding: bool,
}

impl Lines {
    // Sample input: b"{\"t\":\"changed\",\"path\":\"/files\"}\n" emits one reply.
    pub fn push(&mut self, chunk: &[u8], eof: bool, emit: impl FnMut(Option<&[u8]>)) {
        self.push_with_limits(chunk, eof, MAX_LINE_BYTES, MAX_BULK_LINE_BYTES, emit);
    }

    fn push_with_limits(
        &mut self,
        chunk: &[u8],
        eof: bool,
        ordinary: usize,
        bulk: usize,
        mut emit: impl FnMut(Option<&[u8]>),
    ) {
        for piece in chunk.split_inclusive(|&byte| byte == b'\n') {
            let body = piece.strip_suffix(b"\n");
            let bytes = body.unwrap_or(piece);
            if !self.discarding {
                let needed = self.bytes.len() + bytes.len();
                let limit = if BULK_PREFIXES.iter().any(|prefix| {
                    let (head, tail) = prefix.split_at(self.bytes.len().min(prefix.len()));
                    self.bytes.starts_with(head) && bytes.starts_with(tail)
                }) {
                    bulk
                } else {
                    ordinary
                };
                if needed > limit {
                    self.reset(ordinary);
                    self.discarding = true;
                    emit(None);
                } else {
                    if needed > self.bytes.capacity() {
                        let capacity = (self.bytes.capacity() * 2).max(needed).min(limit);
                        self.bytes.reserve_exact(capacity - self.bytes.len());
                    }
                    self.bytes.extend_from_slice(bytes);
                }
            }
            if body.is_some() {
                if !self.discarding {
                    emit(Some(self.bytes.strip_suffix(b"\r").unwrap_or(&self.bytes)));
                    self.reset(ordinary);
                }
                self.discarding = false;
            }
        }
        if eof && !self.bytes.is_empty() {
            emit(Some(&self.bytes));
            self.reset(ordinary);
        }
    }

    fn reset(&mut self, ordinary: usize) {
        if self.bytes.capacity() > ordinary.min(RETAINED_LINE_BYTES) {
            self.bytes = Vec::new();
        } else {
            self.bytes.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_ordinary_reply_releases_capacity_and_next_reply_lands() {
        let mut lines = Lines::default();
        let reply = vec![b'x'; RETAINED_LINE_BYTES + 1];
        lines.push(&reply, false, |_| panic!("incomplete reply"));
        lines.push(b"\n", false, |line| {
            assert_eq!(line, Some(reply.as_slice()))
        });
        assert_eq!(lines.bytes.capacity(), 0);
        lines.push(b"next\n", false, |line| {
            assert_eq!(line, Some(b"next".as_slice()))
        });
    }

    #[test]
    fn atomicity_bulk_path_replies_land_intact_and_release_the_buffer() {
        let mut lines = Lines::default();
        let reply = r#"{"t":"paths","paths":["/a-long-file-name"]}"#;
        for (index, chunk) in reply.as_bytes().chunks(3).enumerate() {
            lines.push_with_limits(chunk, false, 24, 128, |_| {
                panic!("rejected the bulk reply at chunk {index}");
            });
        }
        assert!(lines.bytes.capacity() > 24);
        lines.push_with_limits(b"\n", false, 24, 128, |line| {
            assert_eq!(line, Some(reply.as_bytes()));
        });
        assert_eq!(lines.bytes.capacity(), 0);
    }

    #[test]
    fn atomicity_bulk_roots_exceed_the_ordinary_limit_and_release_the_buffer() {
        assert_large_reply(r#"{"t":"roots","id":1,"job":true,"kind":"copy","paths":["#);
    }

    #[test]
    fn atomicity_bulk_transferdone_releases_the_buffer() {
        assert_large_reply(r#"{"t":"transferdone","id":1,"ok":0,"failed":1,"retryPaths":["#);
    }

    #[test]
    fn atomicity_bulk_trashed_exceeds_the_ordinary_limit_and_releases_the_buffer() {
        assert_large_reply(r#"{"t":"trashed","id":1,"ok":100000,"failed":0,"moved":["#);
    }

    #[test]
    fn atomicity_bulk_filtered_exceeds_the_ordinary_limit_and_releases_the_buffer() {
        let mut lines = Lines::default();
        let mut reply = String::from(r#"{"t":"filtered","id":1,"query":"f","n":2300000,"rows":["#);
        let mut index = 0usize;
        while reply.len() <= MAX_LINE_BYTES {
            if index > 0 {
                reply.push(',');
            }
            reply.push_str(&index.to_string());
            index += 1;
        }
        reply.push_str(r#"],"ms":1.000}"#);
        assert!(reply.len() > MAX_LINE_BYTES);
        for chunk in reply.as_bytes().chunks(8192) {
            lines.push(chunk, false, |_| panic!("rejected the filtered bulk reply"));
        }
        assert!(lines.bytes.capacity() > MAX_LINE_BYTES);
        lines.push(b"\n", false, |line| {
            assert_eq!(line, Some(reply.as_bytes()));
        });
        assert_eq!(lines.bytes.capacity(), 0);
    }

    #[test]
    fn atomicity_bulk_other_file_scaling_replies_release_the_buffer() {
        for prefix in [
            r#"{"t":"fatnames","id":1,"fstype":"exfat","volume":"USB","renames":["#,
            r#"{"t":"trashbrowse","id":1,"op":"delete","ok":true,"failures":["#,
            r#"{"t":"picker","id":1,"op":"select","ok":true,"marks":["#,
            r#"{"t":"devs","devs":{"#,
        ] {
            assert_large_reply(prefix);
        }
    }

    #[test]
    fn atomicity_bulk_menuaction_validate_releases_the_buffer() {
        assert_large_reply(
            r#"{"t":"menuaction","id":1,"op":"validate","ok":true,"action":"rename","paths":["#,
        );
    }

    fn assert_large_reply(prefix: &str) {
        let mut lines = Lines::default();
        let path = "/source/file";
        let entries = MAX_LINE_BYTES / (path.len() + 3) + 1;
        let paths = format!(r#""{path}","#).repeat(entries);
        let reply = format!("{prefix}{}]}}", paths.trim_end_matches(','));
        assert!(reply.len() > MAX_LINE_BYTES);
        for chunk in reply.as_bytes().chunks(8192) {
            lines.push(chunk, false, |_| panic!("rejected the bulk reply"));
        }
        assert!(lines.bytes.capacity() > MAX_LINE_BYTES);
        lines.push(b"\n", false, |line| {
            assert_eq!(line, Some(reply.as_bytes()));
        });
        assert_eq!(lines.bytes.capacity(), 0);
    }

    #[test]
    fn atomicity_oversized_backend_lines_recover_at_next_delimiter() {
        for prefix in [b"ordinary".as_slice(), BULK_PREFIXES[0]] {
            let mut lines = Lines::default();
            let mut rejected = 0;
            let limit = if prefix == BULK_PREFIXES[0] { 64 } else { 24 };
            lines.push_with_limits(prefix, false, 24, 64, |_| panic!("short prefix"));
            for _ in prefix.len()..=limit + 4 {
                lines.push_with_limits(b"x", false, 24, 64, |event| {
                    assert!(event.is_none());
                    rejected += 1;
                });
                assert!(lines.bytes.capacity() <= limit);
            }
            assert_eq!(rejected, 1);
            let mut events = Vec::new();
            lines.push_with_limits(b"discard\n{}\r\nlast", false, 24, 64, |line| {
                events.push(line.map(<[u8]>::to_vec));
            });
            lines.push_with_limits(b"", true, 24, 64, |line| {
                events.push(line.map(<[u8]>::to_vec));
            });
            assert_eq!(events, [Some(b"{}".to_vec()), Some(b"last".to_vec())]);
        }
    }
}
