// Records read and written a block at a time: a delete review holds one per file, and three small calls for each was most of its cost.
use super::{Manifest, Records, LENGTH_BYTES};
use std::io;
use std::os::unix::fs::FileExt;

// What a Reader asks the file for at a time: some 500 node records, against three small reads for each one.
const READ_BLOCK: u64 = 64 * 1024;
// Records a Batch holds before it writes them, so a review of any size keeps a bounded amount in memory.
const BATCH_RECORDS: usize = 512;

// Appends records in blocks of BATCH_RECORDS; nothing it still holds is in the file until flush.
#[derive(Default)]
pub struct Batch {
    held: Vec<Vec<u8>>,
}
impl Batch {
    pub fn push(&mut self, manifest: &mut Manifest, record: Vec<u8>) -> Result<(), String> {
        self.held.push(record);
        if self.held.len() >= BATCH_RECORDS {
            self.flush(manifest)
        } else {
            Ok(())
        }
    }
    pub fn flush(&mut self, manifest: &mut Manifest) -> Result<(), String> {
        if self.held.is_empty() {
            return Ok(());
        }
        let records: Vec<&[u8]> = self.held.iter().map(Vec::as_slice).collect();
        manifest.append_all_labelled("Trash review", &records)?;
        self.held.clear();
        Ok(())
    }
}

// Walks a range in either direction through one block of the file, checking each record as Records does.
pub struct Reader {
    records: Records,
    block: Vec<u8>,
    at: u64,
}
impl Reader {
    // The file only grows, so what the block holds stays right and the new records are read when reached.
    pub fn grow(&mut self, manifest: &Manifest) {
        self.records.end = manifest.end;
    }
    // The bytes at..at+length, the block refilled to hold them and what the walk reaches next.
    fn bytes(&mut self, at: u64, length: u64, forward: bool) -> io::Result<&[u8]> {
        let held = at >= self.at && at + length <= self.at + self.block.len() as u64;
        if !held {
            let size = length.max(READ_BLOCK);
            let from = if forward {
                at
            } else {
                (at + length).saturating_sub(size).max(self.records.start)
            };
            let to = (from + size).min(self.records.end);
            self.block.resize((to - from) as usize, 0);
            self.at = from;
            if let Err(e) = self.records.file.read_exact_at(&mut self.block, from) {
                self.block.clear();
                return Err(e);
            }
        }
        let from = (at - self.at) as usize;
        Ok(&self.block[from..from + length as usize])
    }
    fn length(&mut self, at: u64, forward: bool) -> io::Result<u64> {
        Ok(u64::from_le_bytes(
            self.bytes(at, LENGTH_BYTES, forward)?.try_into().unwrap(),
        ))
    }
    pub fn next(&mut self, offset: &mut u64) -> Result<Option<Vec<u8>>, String> {
        self.read_next(offset).map_err(review_error)
    }

    pub(crate) fn read_next(&mut self, offset: &mut u64) -> io::Result<Option<Vec<u8>>> {
        let (start, end) = (self.records.start, self.records.end);
        if *offset == end {
            return Ok(None);
        }
        if *offset < start || end.saturating_sub(*offset) < 2 * LENGTH_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Truncated Trash review record."));
        }
        let length = self.length(*offset, true)?;
        if length > end - *offset - 2 * LENGTH_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid Trash review length."));
        }
        let record = self.record(*offset, length, true)?;
        *offset += length + 2 * LENGTH_BYTES;
        Ok(Some(record))
    }
    pub fn previous(&mut self, offset: &mut u64) -> Result<Option<Vec<u8>>, String> {
        self.read_previous(offset).map_err(review_error)
    }

    pub(crate) fn read_previous(&mut self, offset: &mut u64) -> io::Result<Option<Vec<u8>>> {
        let (start, end) = (self.records.start, self.records.end);
        if *offset == start {
            return Ok(None);
        }
        if *offset > end || offset.saturating_sub(start) < 2 * LENGTH_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Truncated Trash review record."));
        }
        let length = self.length(*offset - LENGTH_BYTES, false)?;
        if length > *offset - start - 2 * LENGTH_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid Trash review length."));
        }
        let at = *offset - length - 2 * LENGTH_BYTES;
        let record = self.record(at, length, false)?;
        *offset = at;
        Ok(Some(record))
    }
    // The record framed at `at`: both of its lengths must agree, whichever end the walk came from.
    fn record(&mut self, at: u64, length: u64, forward: bool) -> io::Result<Vec<u8>> {
        let framed = self.bytes(at, length + 2 * LENGTH_BYTES, forward)?;
        let expected = length.to_le_bytes();
        let body = framed.len() - LENGTH_BYTES as usize;
        if framed[..LENGTH_BYTES as usize] != expected || framed[body..] != expected {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Damaged Trash review record."));
        }
        Ok(framed[LENGTH_BYTES as usize..body].to_vec())
    }
}
fn review_error(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::InvalidData {
        return error.to_string();
    }
    format!("Could not read Trash review: {error}")
}

impl Records {
    pub fn reader(&self) -> Reader {
        Reader {
            records: self.clone(),
            block: Vec::new(),
            at: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    // Records of many sizes, some longer than a block, read the same through a block as one at a time.
    #[test]
    fn a_reader_walks_both_directions_as_the_records_do() {
        let d = TestDir::new("trash-reader");
        let mut manifest = Manifest::new(d.path()).unwrap();
        let mut batch = Batch::default();
        let written: Vec<Vec<u8>> = (0..2_000usize)
            .map(|i| {
                vec![
                    i as u8;
                    if i % 700 == 3 {
                        READ_BLOCK as usize + i
                    } else {
                        i % 300
                    }
                ]
            })
            .collect();
        for record in &written {
            batch.push(&mut manifest, record.clone()).unwrap();
        }
        batch.flush(&mut manifest).unwrap();
        let records = manifest.records();
        let (mut reader, mut offset, mut one) = (records.reader(), 0, 0);
        for record in &written {
            assert_eq!(reader.next(&mut offset).unwrap().as_ref(), Some(record));
            assert_eq!(records.next(&mut one).unwrap().as_ref(), Some(record));
            assert_eq!(offset, one);
        }
        assert!(reader.next(&mut offset).unwrap().is_none());
        for record in written.iter().rev() {
            assert_eq!(reader.previous(&mut offset).unwrap().as_ref(), Some(record));
        }
        assert!(reader.previous(&mut offset).unwrap().is_none());
    }
    #[test]
    fn a_reader_sees_what_a_growing_queue_gains() {
        let d = TestDir::new("trash-reader-grow");
        let mut manifest = Manifest::new(d.path()).unwrap();
        manifest.append(b"first").unwrap();
        let (mut reader, mut offset) = (manifest.records().reader(), 0);
        assert_eq!(reader.next(&mut offset).unwrap().unwrap(), b"first");
        assert!(reader.next(&mut offset).unwrap().is_none());
        manifest.append(b"second").unwrap();
        reader.grow(&manifest);
        assert_eq!(reader.next(&mut offset).unwrap().unwrap(), b"second");
        assert!(reader.next(&mut offset).unwrap().is_none());
    }
    // A flipped length at either end of a record, and an offset inside one, are refused in both directions.
    #[test]
    fn a_reader_refuses_a_damaged_record() {
        let d = TestDir::new("trash-reader-damage");
        for at in [0u64, 13] {
            let mut manifest = Manifest::new(d.path()).unwrap();
            manifest.append(b"first").unwrap();
            manifest.append(b"second").unwrap();
            manifest
                .file()
                .write_all_at(&4u64.to_le_bytes(), at)
                .unwrap();
            let records = manifest.records();
            let mut forward = 0;
            assert!(records.reader().next(&mut forward).is_err());
            let mut back = 21;
            assert!(records.reader().previous(&mut back).is_err());
        }
        let mut manifest = Manifest::new(d.path()).unwrap();
        manifest.append(b"first").unwrap();
        assert!(manifest.records().reader().next(&mut 10).is_err());
        assert!(manifest.records().reader().previous(&mut 3).is_err());
    }
}
