// The .trashinfo side of a remote restore: read and check the record, then claim it under a private name before it is deleted.
use super::records;
use super::sshfs::{is_transport_error, transport_message};
use super::sshfs_restore::{identity_of, VERIFY_FAILED};
use crate::backend::regfile::RegularFile;
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::undo::ItemIdentity;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

static CLAIM_SEQ: AtomicU64 = AtomicU64::new(0);
static CLAIM_NONCE: OnceLock<u128> = OnceLock::new();

pub(super) fn read_record(
    info_path: &Path,
    trash_root: &Path,
    answered: &(dyn Fn() + Sync),
) -> Result<(RegularFile, ItemIdentity, PathBuf), String> {
    let file = match crate::backend::regfile::open_if_regular(info_path, crate::oflags::O_NOFOLLOW)
    {
        Ok(file) => {
            answered();
            file
        }
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    let meta = match file.metadata() {
        Ok(meta) => {
            answered();
            meta
        }
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    if meta.len() > records::MAX_RECORD_BYTES {
        return Err(VERIFY_FAILED.into());
    }
    let record = ItemIdentity::record(&meta);
    let original = match crate::backend::trashdelete::original_path(file.as_file(), trash_root) {
        Ok(orig) => {
            answered();
            orig
        }
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    Ok((file, record, original))
}

pub(super) struct ClaimedRecord {
    path: PathBuf,
    ours: bool,
}

pub(super) fn claim_record(
    info_dir: &Path,
    info_path: &Path,
    expected: &ItemIdentity,
    answered: &(dyn Fn() + Sync),
) -> Option<ClaimedRecord> {
    let nonce = *CLAIM_NONCE.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    });
    let claim = info_dir.join(format!(
        ".flea-restore-claim-{}-{}-{nonce:x}-{}",
        crate::backend::manifestdir::current_uid(),
        std::process::id(),
        CLAIM_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    if std::fs::rename(info_path, &claim).is_err() {
        return None;
    }
    answered();
    let ours = identity_of(&claim).is_ok_and(|now| expected.same_content(&now));
    answered();
    Some(ClaimedRecord { path: claim, ours })
}

pub(super) fn finish_claim(claim: Option<ClaimedRecord>, info_path: &Path, keep: bool) {
    let Some(claim) = claim else { return };
    if !keep && claim.ours {
        let _ = std::fs::remove_file(&claim.path);
    } else {
        let _ = rename_noreplace(&claim.path, info_path);
    }
}
