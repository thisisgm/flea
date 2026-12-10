// The action format is five unique keys with basic strings and string arrays, bounded before parsing.
use std::collections::HashMap;

pub(crate) const MAX_MANIFEST: usize = 16 * 1024;
const MAX_ARRAY_VALUES: usize = 128;

#[derive(Clone)]
pub(crate) struct Manifest {
    pub name: String,
    pub mime: Vec<String>,
    pub selection: String,
    pub run: Vec<String>,
    pub mode: String,
}

enum Value {
    Text(String),
    List(Vec<String>),
}

// Sample input: name="Inspect"\nmime=["text/*"]\nselection="one"\nrun=["cat","{path}"]\nmode="background"
pub(crate) fn parse(text: &str) -> Result<Manifest, String> {
    if text.len() > MAX_MANIFEST {
        return Err("manifest exceeds 16384 bytes".into());
    }
    let mut reader = Reader { text, at: 0 };
    let mut fields = HashMap::new();
    while reader.space() {
        let start = reader.at;
        while reader.byte().is_some_and(|b| b.is_ascii_alphabetic()) {
            reader.at += 1;
        }
        let key = &text[start..reader.at];
        if !["name", "mime", "selection", "run", "mode"].contains(&key) {
            return Err("unknown manifest key".into());
        }
        reader.horizontal();
        reader.expect(b'=')?;
        reader.horizontal();
        let value = if reader.byte() == Some(b'[') {
            reader.at += 1;
            let mut values = Vec::new();
            reader.space();
            while reader.byte() != Some(b']') {
                values.push(reader.string()?);
                if values.len() > MAX_ARRAY_VALUES {
                    return Err("too many array values".into());
                }
                reader.space();
                if reader.byte() == Some(b']') {
                    break;
                }
                reader.expect(b',')?;
                reader.space();
            }
            reader.expect(b']')?;
            Value::List(values)
        } else {
            Value::Text(reader.string()?)
        };
        if fields.insert(key, value).is_some() {
            return Err("duplicate manifest key".into());
        }
        reader.horizontal();
        if reader.byte() == Some(b'#') {
            reader.comment();
        }
        if reader.byte().is_some_and(|b| b != b'\n' && b != b'\r') {
            return Err("unexpected text after value".into());
        }
    }
    let mut string = |key| match fields.remove(key) {
        Some(Value::Text(value)) if !value.is_empty() => Ok(value),
        _ => Err(format!("{key} must be a nonempty string")),
    };
    let (name, selection, mode) = (string("name")?, string("selection")?, string("mode")?);
    if !["one", "many"].contains(&selection.as_str()) {
        return Err("selection must be one or many".into());
    }
    if !["background", "terminal", "preview"].contains(&mode.as_str()) {
        return Err("unknown action mode".into());
    }
    let mut list = |key| match fields.remove(key) {
        Some(Value::List(value))
            if !value.is_empty() && value.iter().all(|s| !s.is_empty() && !s.contains('\0')) =>
        {
            Ok(value)
        }
        _ => Err(format!("{key} must be a nonempty string array")),
    };
    let (mime, run) = (list("mime")?, list("run")?);
    if mime.iter().any(|p| {
        !p.contains('/')
            || p.chars().any(|c| c.is_whitespace() || c.is_control())
            || p.contains(['[', ']', '\\'])
    }) {
        return Err("MIME globs accept literal characters, * and ?".into());
    }
    if run[0].contains(['{', '}']) || run[0].starts_with('-') {
        return Err("the program must be literal".into());
    }
    for arg in &run {
        let mut rest = arg.as_str();
        while let Some(at) = rest.find(['{', '}']) {
            rest = &rest[at..];
            let Some(end) = rest.find('}') else {
                return Err("unclosed placeholder".into());
            };
            if !["{path}", "{dir}", "{name}", "{stem}", "{ext}"].contains(&&rest[..=end]) {
                return Err("unknown placeholder".into());
            }
            rest = &rest[end + 1..];
        }
    }
    Ok(Manifest {
        name,
        mime,
        selection,
        run,
        mode,
    })
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}
impl Reader<'_> {
    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }
    fn horizontal(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }
    fn comment(&mut self) {
        while self.byte().is_some_and(|b| b != b'\n') {
            self.at += 1;
        }
    }
    fn space(&mut self) -> bool {
        loop {
            while self
                .byte()
                .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            {
                self.at += 1;
            }
            if self.byte() == Some(b'#') {
                self.comment();
            } else {
                return self.byte().is_some();
            }
        }
    }
    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.byte() != Some(byte) {
            return Err(format!("expected {}", byte as char));
        }
        self.at += 1;
        Ok(())
    }
    fn string(&mut self) -> Result<String, String> {
        let start = self.at;
        self.expect(b'"')?;
        let mut escaped = None;
        let mut chunk_start = start;
        while let Some(byte) = self.byte() {
            self.at += 1;
            match byte {
                b'\\' => {
                    self.at += usize::from(self.byte().is_some());
                }
                // Basic strings allow literal tabs; strict JSON rejects them, so escape as \t.
                b'\t' => {
                    let buffer = escaped.get_or_insert_with(String::new);
                    buffer.push_str(&self.text[chunk_start..self.at - 1]);
                    buffer.push_str("\\t");
                    chunk_start = self.at;
                }
                b'"' => {
                    let quoted = if let Some(buffer) = &mut escaped {
                        buffer.push_str(&self.text[chunk_start..self.at]);
                        buffer.as_str()
                    } else {
                        &self.text[start..self.at]
                    };
                    return crate::jsondoc::parse(quoted)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .ok_or_else(|| "invalid string escape".into());
                }
                0..=8 | 10..=31 | 127 => return Err("control character in string".into()),
                _ => {}
            }
        }
        Err("unclosed string".into())
    }
}

#[cfg(test)]
#[path = "../ui_logic_custom_actions/mimeglob.rs"]
mod mimeglob;
#[cfg(not(test))]
use flea::ui_logic_custom_actions::plugins::mime_match;
#[cfg(test)]
use mimeglob::mime_match;

// Use the same byte-oriented MIME glob matcher as plugin menu actions.
pub(crate) fn matches(pattern: &str, value: &str) -> bool {
    mime_match(pattern, value)
}

#[cfg(test)]
#[path = "../ui_logic_custom_actions/mimeglob_proptest.rs"]
mod proptests;

#[cfg(test)]
mod tests {
    use super::*;
    const VALID: &str = r#"name = "Resize to 1600 px"
mime = ["image/*"]
selection = "many"
run = ["magick", "{path}", "-resize",
       "1600x1600>", "{dir}/{stem}-1600.{ext}"]
mode = "background"
"#;

    #[test]
    fn jobs_manifest_accepts_the_specimen_and_rejects_malformed_shapes_whole() {
        let manifest = parse(VALID).unwrap();
        assert_eq!(manifest.run.len(), 5);
        assert_eq!(manifest.name, "Resize to 1600 px");
        for malformed in [
            VALID.replace("many", "zero"),
            VALID.replace("background", "shell"),
            VALID.replace("{path}", "{unknown}"),
            VALID.replace("{path}", "{path"),
            VALID.replace("name =", "other ="),
            format!("{VALID}\nname=\"duplicate\""),
            VALID.replace("\nmime", " mime"),
            VALID.replace("\nmode", " trailing\nmode"),
            VALID.replace("[\"image/*\"]", "\"image/*\""),
            VALID.replace("\"magick\"", "\"{path}\""),
            VALID.replace("mode = \"background\"", ""),
            "x".repeat(MAX_MANIFEST + 1),
        ] {
            assert!(parse(&malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn manifest_keys_require_separate_lines() {
        let text = VALID.replace("\nmime", " mime");
        assert_eq!(
            parse(&text).err().as_deref(),
            Some("unexpected text after value")
        );
    }

    #[test]
    fn manifest_preserves_literal_tabs() -> Result<(), String> {
        let text = VALID
            .replace("Resize to 1600 px", "R\u{e9}duire\t\t\u{00e0} 1600 px")
            .replace("1600x1600>", "1600\tx1600>");
        let manifest = parse(&text)?;
        assert_eq!(manifest.name, "R\u{e9}duire\t\t\u{00e0} 1600 px");
        assert_eq!(manifest.run[3], "1600\tx1600>");
        Ok(())
    }

    #[test]
    fn manifest_preserves_tab_after_escaped_backslash() -> Result<(), String> {
        let text = VALID.replace("1600x1600>", "\\\\\t");
        assert_eq!(parse(&text)?.run[3], "\\\t");
        Ok(())
    }

    #[test]
    fn manifest_rejects_tab_after_active_backslash() {
        for value in ["\\\t", "\t\\\t"] {
            let text = VALID.replace("1600x1600>", value);
            assert_eq!(parse(&text).err().as_deref(), Some("invalid string escape"));
        }
    }

    #[test]
    fn manifest_rejects_other_raw_controls() {
        for control in ['\0', '\x07', '\n', '\x1f', '\x7f'] {
            let text = VALID.replace("1600x1600>", &format!("\t{control}"));
            assert_eq!(
                parse(&text).err().as_deref(),
                Some("control character in string")
            );
        }
    }

    #[test]
    fn jobs_mime_globs_match_the_entire_mime_with_bounded_wildcards() {
        for (pattern, mime, result) in [
            ("image/*", "image/jpeg", true),
            ("image/jp?g", "image/jpeg", true),
            ("text/*", "image/jpeg", false),
            ("image/jpeg", "image/jpeg-extra", false),
            ("*/*", "application/octet-stream", true),
        ] {
            assert_eq!(matches(pattern, mime), result);
        }
    }
}
