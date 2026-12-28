//! The JSON-lines wire: one writer every thread shares, and field readers over a parsed request.
use crate::json::write_escaped;
use crate::jsondoc::Json;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

/// Every reply goes out in one write, so lines never interleave and a listing costs one syscall.
#[derive(Clone)]
pub struct Out(Arc<Mutex<Box<dyn Write + Send>>>);

impl Out {
    pub fn new(sink: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(sink))))
    }

    /// Unbuffered standard output: `Stdout`'s own line buffer would split a long line in two writes.
    pub fn stdout() -> Self {
        struct Raw;
        impl Write for Raw {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let mut out = std::io::stdout().lock();
                out.write_all(bytes)?;
                out.flush()?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        Self::new(Raw)
    }

    pub fn line(&self, line: impl Into<String>) {
        let mut line = line.into();
        line.push('\n');
        self.raw(&line);
    }

    /// `text` is whole lines, each already ended.
    pub fn raw(&self, text: &str) {
        let mut sink = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = sink.write_all(text.as_bytes());
        let _ = sink.flush();
    }

    pub fn error(&self, place: &str, path: &str, message: &str) {
        self.line(error_line(place, path, message));
    }
}

pub fn error_line(place: &str, path: &str, message: &str) -> String {
    let mut line = format!(r#"{{"t":"error","where":"{place}","path":""#);
    write_escaped(&mut line, path);
    line.push_str(r#"","msg":""#);
    write_escaped(&mut line, message);
    line.push_str(r#"","mode":0}"#);
    line
}

/// `"a","b"`: a JSON array's inside.
pub fn quoted<S: AsRef<str>>(items: impl IntoIterator<Item = S>) -> String {
    let mut out = String::new();
    for item in items {
        if !out.is_empty() {
            out.push(',');
        }
        out.push('"');
        write_escaped(&mut out, item.as_ref());
        out.push('"');
    }
    out
}

pub fn joined(rows: &[usize]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(rows.len() * 5);
    for (at, row) in rows.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        let _ = write!(out, "{row}");
    }
    out
}

pub fn text<'a>(doc: &'a Json, key: &str) -> Option<&'a str> {
    doc.get(key).and_then(Json::as_str)
}

pub fn number(doc: &Json, key: &str) -> Option<u64> {
    match doc.get(key) {
        Some(Json::Num(n)) => n.parse().ok(),
        _ => None,
    }
}

pub fn flag(doc: &Json, key: &str) -> Option<bool> {
    doc.get(key).and_then(Json::as_bool)
}

pub fn texts<'a>(doc: &'a Json, key: &str) -> impl Iterator<Item = &'a str> {
    doc.get(key)
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_str)
}

pub fn numbers(doc: &Json, key: &str) -> Vec<usize> {
    doc.get(key)
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .filter_map(|item| match item {
            Json::Num(n) => n.parse().ok(),
            _ => None,
        })
        .collect()
}
