use super::*;

/// Reads a whole archive into its entries, with each one's data.
pub(crate) fn read_all(mut input: &[u8]) -> Result<Vec<(Entry, Vec<u8>)>, Error> {
    let mut reader = Reader::new();
    let mut out: Vec<(Entry, Vec<u8>)> = Vec::new();
    loop {
        let (n, event) = reader.feed(input)?;
        input = &input[n..];
        match event {
            Some(Event::Entry(e)) => out.push((e, Vec::new())),
            Some(Event::Data(d)) => out.last_mut().unwrap().1.extend_from_slice(d),
            Some(Event::EntryEnd) => {}
            Some(Event::Trailer) => return Ok(out),
            None if n == 0 => return Err(Error::BadHeader("truncated")),
            None => {}
        }
    }
}

pub(crate) fn file(name: &str, data: &[u8], ino: u32) -> (Entry, Vec<u8>) {
    (
        Entry {
            name: name.into(),
            mode: 0o100644,
            size: data.len() as u64,
            nlink: 1,
            ino,
            uid: 501,
            gid: 20,
            mtime: 1700000000,
        },
        data.to_vec(),
    )
}

pub(crate) fn odc(entries: &[(Entry, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (entry, data) in entries {
        out.extend(odc_header(entry));
        out.extend_from_slice(data);
    }
    out.extend(odc_trailer());
    out
}

#[test]
fn odc_round_trips() {
    let entries = vec![file("./a.txt", b"hello", 1), file("./empty", b"", 2)];
    assert_eq!(read_all(&odc(&entries)).unwrap(), entries);
}

#[test]
fn reads_byte_by_byte() {
    let entries = vec![file("./a.txt", b"hello", 1), file("./b", b"xy", 2)];
    let archive = odc(&entries);
    let mut reader = Reader::new();
    let mut data = Vec::new();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let mut byte = &archive[i..i + 1];
        loop {
            let (n, event) = reader.feed(byte).unwrap();
            byte = &byte[n..];
            match event {
                Some(Event::Entry(e)) => names.push(e.name),
                Some(Event::Data(d)) => data.extend_from_slice(d),
                None if byte.is_empty() => break,
                _ => {}
            }
        }
    }
    assert!(reader.is_done());
    assert_eq!(names, ["./a.txt", "./b"]);
    assert_eq!(data, b"helloxy");
}

#[test]
fn rejects_bad_headers() {
    let mut archive = odc(&[file("./a", b"x", 1)]);
    archive[20] = b'9';
    assert_eq!(
        read_all(&archive),
        Err(Error::BadHeader("non-numeric field"))
    );

    assert_eq!(read_all(b"070702000000"), Err(Error::BadMagic));

    let mut long = odc(&[file("./a", b"x", 1)]);
    long[59..65].copy_from_slice(b"777777");
    assert_eq!(read_all(&long), Err(Error::NameTooLong));

    let mut unterminated = odc(&[file("./a", b"x", 1)]);
    unterminated[76 + 3] = b'x';
    assert_eq!(
        read_all(&unterminated),
        Err(Error::BadHeader("name not NUL-terminated"))
    );
}
