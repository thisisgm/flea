use super::*;

/// Decodes a whole stream with a small output buffer.
pub(crate) fn decode_all(kind: Compressor, mut input: &[u8]) -> Result<Vec<u8>, Error> {
    let mut decoder = Decoder::new(kind, 1 << 20);
    let mut out = Vec::new();
    let mut buf = [0; 1000];
    loop {
        let p = decoder.decode(input, &mut buf)?;
        out.extend_from_slice(&buf[..p.produced]);
        input = &input[p.consumed..];
        if p.consumed == 0 && p.produced == 0 {
            break;
        }
    }
    if !decoder.at_boundary() {
        return Err(Error::DvZip("truncated"));
    }
    Ok(out)
}

fn sample() -> Vec<u8> {
    (0..200_000u32)
        .flat_map(|i| (i % 251).to_le_bytes())
        .collect()
}

#[test]
fn gzip_round_trips() {
    let data = sample();
    let mut enc = Encoder::new(Compressor::Gzip, Compression::fast());
    let mut stream = enc.write(&data[..1000]);
    stream.extend(enc.write(&data[1000..]));
    stream.extend(enc.finish());
    assert_eq!(decode_all(Compressor::Gzip, &stream).unwrap(), data);
}

#[test]
fn gzip_reads_headers_with_optional_fields() {
    let mut gz = flate2::GzBuilder::new()
        .filename("archive.cpio")
        .comment("hi")
        .extra(vec![1, 2, 3])
        .write(Vec::new(), Compression::default());
    gz.write_all(b"hello").unwrap();
    let stream = gz.finish().unwrap();
    assert_eq!(decode_all(Compressor::Gzip, &stream).unwrap(), b"hello");
}

#[test]
fn gzip_rejects_bad_checksums() {
    let mut enc = Encoder::new(Compressor::Gzip, Compression::fast());
    let mut stream = enc.write(b"hello");
    stream.extend(enc.finish());
    let n = stream.len();
    stream[n - 8] ^= 1;
    assert_eq!(
        decode_all(Compressor::Gzip, &stream),
        Err(Error::Gzip("checksum mismatch"))
    );
}

// spec: DVZ-2
#[test]
fn dvzip_round_trips_in_64k_pieces() {
    let data = sample();
    let mut enc = Encoder::new(Compressor::DvZip, Compression::new(6));
    let mut stream = Vec::new();
    for piece in data.chunks(7777) {
        stream.extend(enc.write(piece));
    }
    stream.extend(enc.finish());
    assert_eq!(decode_all(Compressor::DvZip, &stream).unwrap(), data);
    assert_eq!(chunk_count(&stream), data.len().div_ceil(DVZIP_PIECE));
}

pub(crate) fn chunk_count(mut stream: &[u8]) -> usize {
    let mut n = 0;
    while !stream.is_empty() {
        let len = u32::from_be_bytes(stream[..4].try_into().unwrap()) as usize;
        stream = &stream[4 + len..];
        n += 1;
    }
    n
}

/// A stored chunk (DVZ-1).
fn stored_chunk(data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32 | STORED).to_be_bytes().to_vec();
    out.extend_from_slice(data);
    out
}

// spec: T-DVZ-2
#[test]
fn dvzip_takes_stored_chunks_between_compressed_ones() {
    // As an iPhone sends a photo: the archive's header compressed, the
    // JPEG's bytes stored, the trailer compressed.
    let data = sample();
    let (head, rest) = data.split_at(1000);
    let (middle, tail) = rest.split_at(150_000);
    let mut stream = dvzip_chunk(head, Compression::default());
    for piece in middle.chunks(DVZIP_PIECE) {
        stream.extend(stored_chunk(piece));
    }
    stream.extend(dvzip_chunk(tail, Compression::default()));
    assert_eq!(decode_all(Compressor::DvZip, &stream).unwrap(), data);

    // Fed a byte at a time, into a small buffer.
    let mut decoder = Decoder::new(Compressor::DvZip, 1 << 20);
    let mut out = Vec::new();
    let mut buf = [0; 7];
    for byte in stream.chunks(1) {
        let mut input = byte;
        loop {
            let p = decoder.decode(input, &mut buf).unwrap();
            out.extend_from_slice(&buf[..p.produced]);
            input = &input[p.consumed..];
            if p.consumed == 0 && p.produced == 0 {
                break;
            }
        }
    }
    assert!(decoder.at_boundary());
    assert_eq!(out, data);

    // A stored chunk cut short.
    let mut cut = stored_chunk(b"hello");
    cut.pop();
    assert_eq!(
        decode_all(Compressor::DvZip, &cut),
        Err(Error::DvZip("truncated"))
    );
}

// spec: DVZ-3, DVZ-4
#[test]
fn dvzip_rejects_bad_chunks() {
    let good = dvzip_chunk(b"hello", Compression::default());

    // A length running past the end of the body.
    let mut long = good.clone();
    long[3] += 1;
    assert!(decode_all(Compressor::DvZip, &long).is_err());

    // A length shorter than the zlib stream.
    let mut short = good.clone();
    short[3] -= 1;
    short.pop();
    assert!(decode_all(Compressor::DvZip, &short).is_err());

    // Data after the zlib stream, inside the chunk.
    let mut extra = good.clone();
    extra[3] += 1;
    extra.push(0);
    assert_eq!(
        decode_all(Compressor::DvZip, &extra),
        Err(Error::DvZip("data after the chunk's zlib stream"))
    );

    // Past the configured limit, and empty.
    let mut decoder = DvZipDecoder::new(4);
    assert!(decoder.decode(&good, &mut [0; 100]).is_err());
    let mut decoder = DvZipDecoder::new(100);
    assert!(decoder.decode(&[0, 0, 0, 0], &mut [0; 100]).is_err());

    // DVZ-3: a stored chunk is bounded like any other.
    let mut stored = vec![0x80, 0, 0, 5];
    stored.extend_from_slice(b"hello");
    let mut decoder = DvZipDecoder::new(4);
    assert!(decoder.decode(&stored, &mut [0; 100]).is_err());
    assert_eq!(
        decode_all(Compressor::DvZip, &[0x80, 0, 0, 0]),
        Err(Error::DvZip("bad chunk length"))
    );

    // Raw deflate, not zlib.
    let mut raw = vec![0, 0, 0, 7];
    raw.extend_from_slice(&[0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00]);
    assert!(decode_all(Compressor::DvZip, &raw).is_err());
}

// spec: SEC-3
#[test]
fn output_per_call_is_bounded() {
    let zeros = vec![0; 1 << 22];
    let mut enc = Encoder::new(Compressor::Gzip, Compression::best());
    let mut stream = enc.write(&zeros);
    stream.extend(enc.finish());
    let mut decoder = Decoder::new(Compressor::Gzip, 0);
    let mut out = [0; 4096];
    let p = decoder.decode(&stream, &mut out).unwrap();
    assert!(p.produced <= out.len());
}
