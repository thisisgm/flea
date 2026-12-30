// Optional retry order, accessed only with the journal flock held. The v3 document is authoritative.
use super::Staged;
use crate::backend::regfile;
use crate::oflags::O_NOFOLLOW;
use std::fmt::Write as _;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const FILE: &str = "undo-journal.claims";
// Two generations, four stat fields, and at most 50 u64 sequences fit well below this.
const MAX_BYTES: u64 = 2048;

fn key(meta: &Metadata, staged: &Staged) -> String {
    // Older writers replace the journal even when they leave both generations alone.
    format!("{} {} {} {} {} {}", staged.push_gen, staged.job_gen, meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
}

pub(super) fn load(dir: &Path, journal: &Metadata, staged: &mut Staged) {
    let Ok(bytes) = regfile::read_bytes(&dir.join(FILE), MAX_BYTES, O_NOFOLLOW) else { return };
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    // The final newline also rejects an interrupted write before the last sequence was saved.
    let Some((saved, orders)) = text.strip_suffix('\n').and_then(|text| text.split_once('\n')) else { return };
    if saved != key(journal, staged) || orders.contains('\n') {
        return;
    }
    if let Ok(sequences) = orders.split(' ').map(str::parse::<u64>).collect() {
        staged.restore_claim_sequences(sequences);
    }
}

pub(super) fn store(dir: &Path, journal: &File, staged: &Staged) {
    let path = dir.join(FILE);
    let _ = fs::remove_file(&path);
    let mut orders = staged.claim_sequences();
    let Some(first) = orders.next() else { return };
    let Ok(meta) = journal.metadata() else { return };
    let mut text = format!("{}\n{first}", key(&meta, staged));
    for order in orders {
        let _ = write!(text, " {order}");
    }
    text.push('\n');
    if let Ok(mut file) = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)
        && file.write_all(text.as_bytes()).is_err()
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use crate::backend::undo::{moved, Entry, ItemIdentity};
    use crate::backend::undoshare::{claim_undo_matching, lock, push_entry, put_back, Shared, JOURNAL_FILE};

    #[test]
    fn an_older_writer_replacing_the_journal_drops_sidecar_order() {
        let sandbox = TestDir::new("xundo-sidecar-stale");
        let dir = sandbox.join("history");
        let shared = Shared::at(dir.clone()).unwrap();
        let from = sandbox.file("a", "payload");
        let to = sandbox.join("b");
        let before = ItemIdentity::inspect(&from).unwrap();
        fs::rename(&from, &to).unwrap();
        let entry = Entry { op: "rename".into(), steps: vec![moved(&from, &to, before).unwrap()] };
        assert!(push_entry(&shared, &entry).is_ok());

        let (entry, order) = claim_undo_matching(&shared, None, true).unwrap().unwrap();
        assert!(put_back(&shared, Some(&entry), &[], order).unwrap());
        let sidecar = dir.join(FILE);
        assert!(sidecar.is_file());

        {
            let _guard = lock(&shared).unwrap();
            let path = dir.join(JOURNAL_FILE);
            let replacement = dir.join("old-writer.tmp");
            fs::copy(&path, &replacement).unwrap();
            fs::rename(replacement, path).unwrap();
        }

        let (next, next_order) = claim_undo_matching(&shared, None, true).unwrap().unwrap();
        assert_eq!(next, entry);
        assert_eq!(next_order.generation, order.generation);
        assert_ne!(next_order.sequence, order.sequence);
        assert!(!sidecar.exists());
    }
}
