use super::*;

/// Encodes a value as `bplist00`. Values aren't shared, so the output can be
/// larger than Apple's, but it decodes to the same structure.
pub fn to_bytes(value: &Value) -> Vec<u8> {
    let mut objects = Vec::new();
    flatten(value, &mut objects);
    let count = objects.len();
    let ref_size = int_size(count as u64 - 1);

    let mut out = MAGIC.to_vec();
    let mut offsets = Vec::with_capacity(count);
    for object in &objects {
        offsets.push(out.len() as u64);
        encode(object, ref_size, &mut out);
    }
    let table_offset = out.len() as u64;
    let offset_size = int_size(table_offset);
    for offset in offsets {
        out.extend_from_slice(&offset.to_be_bytes()[8 - offset_size..]);
    }
    out.extend_from_slice(&[0; 6]);
    out.push(offset_size as u8);
    out.push(ref_size as u8);
    out.extend_from_slice(&(count as u64).to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&table_offset.to_be_bytes());
    out
}

/// One object in the output, with containers holding their children's
/// object indexes.
enum Flat<'a> {
    Leaf(&'a Value),
    Key(&'a str),
    Array(Vec<usize>),
    Dict(Vec<usize>, Vec<usize>),
}

fn flatten<'a>(value: &'a Value, objects: &mut Vec<Flat<'a>>) -> usize {
    let index = objects.len();
    match value {
        Value::Array(items) => {
            objects.push(Flat::Array(Vec::new()));
            let refs = items.iter().map(|v| flatten(v, objects)).collect();
            objects[index] = Flat::Array(refs);
        }
        Value::Dict(dict) => {
            objects.push(Flat::Dict(Vec::new(), Vec::new()));
            let keys = dict
                .keys()
                .map(|k| {
                    objects.push(Flat::Key(k));
                    objects.len() - 1
                })
                .collect();
            let values = dict.values().map(|v| flatten(v, objects)).collect();
            objects[index] = Flat::Dict(keys, values);
        }
        _ => objects.push(Flat::Leaf(value)),
    }
    index
}

fn encode(object: &Flat, ref_size: usize, out: &mut Vec<u8>) {
    let refs = |refs: &[usize], out: &mut Vec<u8>| {
        for &r in refs {
            out.extend_from_slice(&(r as u64).to_be_bytes()[8 - ref_size..]);
        }
    };
    match object {
        Flat::Key(s) => encode_string(s, out),
        Flat::Array(items) => {
            header(0xa, items.len(), out);
            refs(items, out);
        }
        Flat::Dict(keys, values) => {
            header(0xd, keys.len(), out);
            refs(keys, out);
            refs(values, out);
        }
        Flat::Leaf(value) => match value {
            Value::Bool(false) => out.push(0x08),
            Value::Bool(true) => out.push(0x09),
            Value::Integer(i) => encode_int(*i, out),
            Value::Real(r) => {
                out.push(0x23);
                out.extend_from_slice(&r.to_be_bytes());
            }
            Value::Date(d) => {
                out.push(0x33);
                out.extend_from_slice(&d.to_be_bytes());
            }
            Value::Data(d) => {
                header(0x4, d.len(), out);
                out.extend_from_slice(d);
            }
            Value::String(s) => encode_string(s, out),
            Value::Uid(u) => {
                let n = int_size(*u);
                out.push(0x80 | (n as u8 - 1));
                out.extend_from_slice(&u.to_be_bytes()[8 - n..]);
            }
            Value::Array(_) | Value::Dict(_) => unreachable!("containers are flattened"),
        },
    }
}

fn encode_string(s: &str, out: &mut Vec<u8>) {
    if s.is_ascii() {
        header(0x5, s.len(), out);
        out.extend_from_slice(s.as_bytes());
    } else {
        let units: Vec<u16> = s.encode_utf16().collect();
        header(0x6, units.len(), out);
        for u in units {
            out.extend_from_slice(&u.to_be_bytes());
        }
    }
}

fn header(kind: u8, len: usize, out: &mut Vec<u8>) {
    if len < 0x0f {
        out.push(kind << 4 | len as u8);
    } else {
        out.push(kind << 4 | 0x0f);
        encode_int(len as i64, out);
    }
}

/// Non-negative integers use the smallest of 1, 2, 4 or 8 bytes (all but 8
/// are read as unsigned); negative ones always use 8.
fn encode_int(i: i64, out: &mut Vec<u8>) {
    let n = if i < 0 { 8 } else { int_size(i as u64) };
    out.push(0x10 | n.trailing_zeros() as u8);
    out.extend_from_slice(&i.to_be_bytes()[8 - n..]);
}

/// Bytes needed for an unsigned value: 1, 2, 4 or 8.
fn int_size(v: u64) -> usize {
    match v {
        0..=0xff => 1,
        0x100..=0xffff => 2,
        0x1_0000..=0xffff_ffff => 4,
        _ => 8,
    }
}
