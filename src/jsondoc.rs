// One whole JSON document in and out, which src/json.rs deliberately is not: it scans one wire line.
use crate::json::write_escaped;

#[path = "jsondoc_parse.rs"]
mod parser;
pub(crate) use parser::parse_with_root_keys;

#[cfg(test)]
#[path = "jsondoc_cost.rs"]
pub(crate) mod cost;
// A hand-edited state file is an input, so nesting is bounded rather than recursed until the stack ends.
pub const MAX_DEPTH: usize = 32;

pub const INDENT: &str = "  ";

// Num keeps the literal it was written with, so 192 stays 192 and 1.0 stays 1.0 across a rewrite.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs
                .iter()
                .find(|(k, _)| {
                    #[cfg(test)]
                    cost::compare(k, key);
                    k == key
                })
                .map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => n.parse::<f64>().ok(),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Num(n) => n.parse::<u64>().ok(),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) => n.parse::<i64>().ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(pairs) => Some(pairs.as_slice()),
            _ => None,
        }
    }
}

// Sample input: {"view":"list","columns":["name","size"],"places":{"sidebarWidth":192}}
pub fn parse(text: &str) -> Result<Json, String> {
    parse_with_root_keys(text.as_bytes(), |_| {})
}

pub fn render(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, Some(0));
    out.push('\n');
    out
}

// Only the library's IPC layer renders compact lines; the binary builds this module without src/ipc.
#[allow(dead_code)]
pub fn render_compact(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, None);
    out
}

// One value as it renders at `depth` inside a larger document, with no trailing newline.
pub fn render_at(value: &Json, depth: usize) -> String {
    let mut out = String::new();
    write_value(&mut out, value, Some(depth));
    out
}

fn write_value(out: &mut String, value: &Json, depth: Option<usize>) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Num(n) => out.push_str(n),
        Json::Str(s) => {
            out.push('"');
            write_escaped(out, s);
            out.push('"');
        }
        Json::Arr(items) => write_items(out, items.iter().map(|v| (None, v)), depth, '[', ']'),
        Json::Obj(pairs) => write_items(
            out,
            pairs.iter().map(|(k, v)| (Some(k.as_str()), v)),
            depth,
            '{',
            '}',
        ),
    }
}

// An empty container stays on one line, because {} reads better than a brace with nothing between.
fn write_items<'a>(
    out: &mut String,
    items: impl ExactSizeIterator<Item = (Option<&'a str>, &'a Json)>,
    depth: Option<usize>,
    open: char,
    close: char,
) {
    out.push(open);
    if items.len() == 0 {
        out.push(close);
        return;
    }
    for (i, (key, value)) in items.enumerate() {
        if i > 0 {
            out.push(',');
        }
        if let Some(depth) = depth {
            out.push('\n');
            out.push_str(&INDENT.repeat(depth + 1));
        }
        if let Some(k) = key {
            out.push('"');
            write_escaped(out, k);
            out.push_str("\":");
            if depth.is_some() {
                out.push(' ');
            }
        }
        write_value(out, value, depth.map(|depth| depth + 1));
    }
    if let Some(depth) = depth {
        out.push('\n');
        out.push_str(&INDENT.repeat(depth));
    }
    out.push(close);
}

#[cfg(test)]
#[path = "jsondoc_tests.rs"]
mod tests;
