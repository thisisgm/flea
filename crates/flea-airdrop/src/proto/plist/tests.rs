use super::*;

fn dict(entries: &[(&str, Value)]) -> Value {
    Value::Dict(
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    )
}

#[test]
fn round_trips() {
    let value = dict(&[
        ("bool", true.into()),
        ("negative", (-5i64).into()),
        ("big", 0x1_0000_0000i64.into()),
        ("data", vec![0u8; 300].into()),
        ("ascii", "hello".into()),
        ("unicode", "John\u{2019}s iPhone \u{1F600}".into()),
        ("real", Value::Real(1.5)),
        ("date", Value::Date(700000000.0)),
        ("uid", Value::Uid(7)),
        (
            "array",
            Value::Array((0..20).map(|i| Value::Integer(i * 1000)).collect()),
        ),
        ("empty", dict(&[])),
    ]);
    let bytes = to_bytes(&value);
    assert_eq!(from_bytes(&bytes, &Limits::default()).unwrap(), value);
}

#[test]
fn many_objects_use_wide_references() {
    let value = Value::Array((0..70000).map(Value::Integer).collect());
    let limits = Limits {
        max_values: 100_000,
        ..Limits::default()
    };
    assert_eq!(from_bytes(&to_bytes(&value), &limits).unwrap(), value);
}

// spec: SEC-6
#[test]
fn rejects_xml_and_other_versions() {
    let xml = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict/></plist>";
    assert_eq!(from_bytes(xml, &Limits::default()), Err(Error::NotBplist00));
    let mut v1 = to_bytes(&dict(&[]));
    v1[7] = b'1';
    assert_eq!(from_bytes(&v1, &Limits::default()), Err(Error::NotBplist00));
}

/// Arrays nested `depth` levels, built by hand so the writer's own
/// recursion isn't what's tested.
pub(crate) fn nested(depth: usize) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let mut offsets = Vec::new();
    for i in 0..depth {
        offsets.push(out.len() as u64);
        if i + 1 < depth {
            out.push(0xa1);
            out.extend_from_slice(&((i + 1) as u16).to_be_bytes());
        } else {
            out.push(0xa0);
        }
    }
    let table = out.len() as u64;
    for o in offsets {
        out.extend_from_slice(&(o as u16).to_be_bytes());
    }
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&[2, 2]);
    out.extend_from_slice(&(depth as u64).to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&table.to_be_bytes());
    out
}

// spec: SEC-6
#[test]
fn caps_depth_at_64() {
    assert!(from_bytes(&nested(64), &Limits::default()).is_ok());
    assert_eq!(
        from_bytes(&nested(65), &Limits::default()),
        Err(Error::TooDeep)
    );
    assert_eq!(
        from_bytes(&nested(200), &Limits::default()),
        Err(Error::TooDeep)
    );
}

#[test]
fn rejects_cycles() {
    // Object 0 is an array holding itself.
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&[0xa1, 0]);
    out.extend_from_slice(&[8]);
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(&1u64.to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&10u64.to_be_bytes());
    assert_eq!(from_bytes(&out, &Limits::default()), Err(Error::Cycle));
}

// spec: SEC-3
#[test]
fn shared_references_cannot_expand_without_bound() {
    // Each array holds the next one twice: 2^40 values from 41 objects.
    let n = 41;
    let mut out = MAGIC.to_vec();
    let mut offsets = Vec::new();
    for i in 0..n {
        offsets.push(out.len() as u8);
        if i + 1 < n {
            out.extend_from_slice(&[0xa2, i as u8 + 1, i as u8 + 1]);
        } else {
            out.push(0x08);
        }
    }
    let table = out.len() as u64;
    out.extend_from_slice(&offsets);
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(&(n as u64).to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&table.to_be_bytes());
    assert_eq!(
        from_bytes(&out, &Limits::default()),
        Err(Error::TooManyValues)
    );
}

// spec: SEC-3
#[test]
fn shared_data_cannot_expand_without_bound() {
    // An array that references one 64 KiB data object 1000 times: 64 MB
    // of output from a 66 KB plist.
    let n = 1000u16;
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&[0xaf, 0x11]);
    out.extend_from_slice(&n.to_be_bytes());
    for _ in 0..n {
        out.extend_from_slice(&1u16.to_be_bytes());
    }
    let data = out.len() as u32;
    out.extend_from_slice(&[0x4f, 0x12]);
    out.extend_from_slice(&(1u32 << 16).to_be_bytes());
    out.extend(std::iter::repeat_n(0, 1 << 16));
    let table = out.len() as u64;
    out.extend_from_slice(&8u32.to_be_bytes());
    out.extend_from_slice(&data.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&[4, 2]);
    out.extend_from_slice(&2u64.to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&table.to_be_bytes());
    assert_eq!(
        from_bytes(&out, &Limits::default()),
        Err(Error::TooManyBytes)
    );
    let limits = Limits {
        max_bytes: usize::MAX,
        ..Limits::default()
    };
    let Ok(Value::Array(items)) = from_bytes(&out, &limits) else {
        panic!("the same plist should decode without the byte cap");
    };
    assert_eq!(items.len(), n as usize);
}

// spec: SEC-3
#[test]
fn caps_size() {
    let bytes = to_bytes(&Value::Data(vec![0; 2000]));
    let limits = Limits {
        max_size: 1000,
        ..Limits::default()
    };
    assert_eq!(from_bytes(&bytes, &limits), Err(Error::TooLarge));
}

#[test]
fn rejects_truncation_everywhere() {
    let bytes = to_bytes(&dict(&[
        ("a", "b".into()),
        ("c", Value::Array(vec![1.into()])),
    ]));
    for len in 0..bytes.len() {
        assert!(from_bytes(&bytes[..len], &Limits::default()).is_err());
    }
}

#[test]
fn rejects_duplicate_keys() {
    // {"a": true, "a": false}, sharing the key object.
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&[0xd2, 1, 1, 2, 3]); // obj 0 at 8
    out.extend_from_slice(&[0x51, b'a']); // obj 1 at 13
    out.push(0x09); // obj 2 at 15
    out.push(0x08); // obj 3 at 16
    let table = out.len() as u64;
    out.extend_from_slice(&[8, 13, 15, 16]);
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(&4u64.to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&table.to_be_bytes());
    assert_eq!(
        from_bytes(&out, &Limits::default()),
        Err(Error::Malformed("duplicate dictionary key"))
    );
}
