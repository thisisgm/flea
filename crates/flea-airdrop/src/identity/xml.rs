use std::io;

use base64::Engine;
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

use crate::proto::plist::{Dict, Value};

pub fn decode(bytes: &[u8]) -> io::Result<Value> {
    let mut reader = Reader::from_reader(bytes);
    loop {
        match reader.read_event().map_err(bad)? {
            Event::Decl(_) | Event::DocType(_) | Event::Comment(_) => {}
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::Start(tag) if tag.name().as_ref() == b"plist" => break,
            _ => return Err(bad("Missing plist root.")),
        }
    }
    let value = read_value(&mut reader, 0)?.ok_or_else(|| bad("Empty plist."))?;
    if read_value(&mut reader, 0)?.is_some() {
        return Err(bad("Multiple plist roots."));
    }
    Ok(value)
}

fn read_value(reader: &mut Reader<&[u8]>, depth: usize) -> io::Result<Option<Value>> {
    if depth >= 16 {
        return Err(bad("XML plist exceeds nesting limit."));
    }
    loop {
        match reader.read_event().map_err(bad)? {
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            Event::Comment(_) => {}
            Event::Start(tag) => return parse_tag(reader, &tag, depth).map(Some),
            Event::Empty(tag) => return empty(&tag).map(Some),
            Event::End(_) => return Ok(None),
            _ => return Err(bad("Invalid XML plist event.")),
        }
    }
}

fn parse_tag(reader: &mut Reader<&[u8]>, tag: &BytesStart<'_>, depth: usize) -> io::Result<Value> {
    match tag.name().as_ref() {
        b"dict" => {
            let mut values = Dict::new();
            while let Some(key) = read_value(reader, depth + 1)? {
                let Value::String(key) = key else {
                    return Err(bad("Invalid plist key."));
                };
                let value =
                    read_value(reader, depth + 1)?.ok_or_else(|| bad("Missing plist value."))?;
                if values.insert(key, value).is_some() {
                    return Err(bad("Duplicate plist key."));
                }
            }
            Ok(Value::Dict(values))
        }
        b"array" => {
            let mut values = Vec::new();
            while let Some(value) = read_value(reader, depth + 1)? {
                values.push(value);
            }
            Ok(Value::Array(values))
        }
        _ => {
            let text = reader.read_text(tag.name()).map_err(bad)?;
            let text = std::str::from_utf8(&text).map_err(bad)?;
            if text.contains('<') {
                return Err(bad("Malformed plist text."));
            }
            match tag.name().as_ref() {
                b"key" | b"string" => Ok(Value::String(
                    quick_xml::escape::unescape(text).map_err(bad)?.into_owned(),
                )),
                b"date" => {
                    let date = OffsetDateTime::parse(text, &Rfc3339).map_err(bad)?;
                    Ok(Value::Date(date.unix_timestamp() as f64 - 978_307_200.0))
                }
                b"integer" => Ok(Value::Integer(text.trim().parse().map_err(bad)?)),
                b"real" => Ok(Value::Real(text.trim().parse().map_err(bad)?)),
                b"data" => {
                    let compact = text
                        .bytes()
                        .filter(|byte| !byte.is_ascii_whitespace())
                        .collect::<Vec<_>>();
                    Ok(Value::Data(
                        base64::engine::general_purpose::STANDARD
                            .decode(compact)
                            .map_err(bad)?,
                    ))
                }
                b"true" | b"false" if text.trim().is_empty() => empty(tag),
                _ => Err(bad("Unknown XML plist value.")),
            }
        }
    }
}

fn empty(tag: &BytesStart<'_>) -> io::Result<Value> {
    match tag.name().as_ref() {
        b"true" => Ok(Value::Bool(true)),
        b"false" => Ok(Value::Bool(false)),
        b"string" => Ok(Value::String(String::new())),
        b"data" => Ok(Value::Data(Vec::new())),
        b"dict" => Ok(Value::Dict(Dict::new())),
        b"array" => Ok(Value::Array(Vec::new())),
        _ => Err(bad("Unexpected empty XML plist value.")),
    }
}

fn bad(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
