//! Zero-DOM streaming JSON scanner for ripgrep `--json` lines.
use std::borrow::Cow;

#[cfg(test)]
#[path = "contentsscan_tests.rs"]
mod tests;

const MAX_JSON_DEPTH: u8 = 64;

pub(super) struct Scanner<'a> {
    pub(super) text: &'a str,
    pub(super) bytes: &'a [u8],
    pub(super) at: usize,
}

impl<'a> Scanner<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            at: 0,
        }
    }

    #[inline]
    pub(super) fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.at) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    #[inline]
    pub(super) fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    pub(super) fn consume(&mut self, byte: u8) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err("invalid ripgrep JSON".into())
        }
    }

    // Borrows directly when unescaped (the common case); falls back to jsonstring::parse_string for escapes.
    pub(super) fn read_str(&mut self) -> Result<Cow<'a, str>, String> {
        self.skip_ws();
        if self.peek() != Some(b'"') {
            return Err("invalid ripgrep JSON string".into());
        }
        let start = self.at + 1;
        let mut i = start;
        while let Some(&b) = self.bytes.get(i) {
            if b == b'"' {
                self.at = i + 1;
                return Ok(Cow::Borrowed(&self.text[start..i]));
            }
            if b == b'\\' {
                // Ripgrep normally ends lines.text with an escaped newline.
                if self.bytes.get(i + 1..i + 3) == Some(b"n\"") {
                    let mut value = String::with_capacity(i - start + 1);
                    value.push_str(&self.text[start..i]);
                    value.push('\n');
                    self.at = i + 3;
                    return Ok(Cow::Owned(value));
                }
                return crate::jsonstring::parse_string(self.bytes, &mut self.at).map(Cow::Owned);
            }
            if b < 0x20 {
                return Err("unescaped control byte in ripgrep JSON".into());
            }
            i += 1;
        }
        Err("unterminated ripgrep JSON string".into())
    }

    pub(super) fn read_uint(&mut self) -> Result<Option<usize>, String> {
        self.skip_ws();
        let start = self.at;
        self.skip_number()?;
        Ok(self.text[start..self.at].parse::<usize>().ok())
    }

    fn skip_number(&mut self) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.at += 1;
                }
            }
            _ => return Err("invalid ripgrep JSON number".into()),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err("invalid ripgrep JSON number".into());
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err("invalid ripgrep JSON number".into());
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.at += 1;
            }
        }
        Ok(())
    }

    pub(super) fn skip_value(&mut self, depth: u8) -> Result<(), String> {
        if depth >= MAX_JSON_DEPTH {
            return Err("ripgrep JSON nesting too deep".into());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => {
                let _ = self.read_str()?;
                Ok(())
            }
            Some(b'{') => self.for_each_member(|s, _| s.skip_value(depth + 1)),
            Some(b'[') => {
                self.at += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(());
                }
                loop {
                    self.skip_value(depth + 1)?;
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(());
                        }
                        _ => return Err("invalid ripgrep JSON array".into()),
                    }
                }
            }
            Some(b't') if self.bytes[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(())
            }
            Some(b'f') if self.bytes[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(())
            }
            Some(b'n') if self.bytes[self.at..].starts_with(b"null") => {
                self.at += 4;
                Ok(())
            }
            Some(b'-' | b'0'..=b'9') => self.skip_number(),
            _ => Err("invalid ripgrep JSON value".into()),
        }
    }

    pub(super) fn for_each_member(
        &mut self,
        mut on_field: impl FnMut(&mut Self, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.consume(b'{')?;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(());
        }
        loop {
            let key = self.read_str()?;
            self.consume(b':')?;
            on_field(self, &key)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(());
                }
                _ => return Err("invalid ripgrep JSON object".into()),
            }
        }
    }
}
