use super::{
    finish_restore, handback_lock, show_card, write_carry, CARD_FILE, CARRY_FILE, WANT_FILE,
};
use flea::airdrop_wifi_io;
use flea::ui_logic_send_share::airdrop_wifi;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

// A replacement starts as soon as the old run exits. Give it time to take the carry before recovering it.
pub(super) const RECOVERY_DELAY: Duration = Duration::from_secs(5);

pub(super) fn recovery_error(step: &str, error: impl std::fmt::Display) {
    let _ = writeln!(io::stdout().lock(), "flea: AirDrop Wi-Fi {step}: {error}");
}

fn want_held(path: &Path) -> bool {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(error) => {
            recovery_error("open replacement lock", error);
            return false;
        }
    };
    match file.try_lock() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(error)) => {
            recovery_error("probe replacement lock", error);
            false
        }
    }
}

pub(super) fn recover(body: &str) {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        recovery_error("locate recovery files", "XDG_RUNTIME_DIR is unset");
        return;
    };
    let Ok(ticket) = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .inspect_err(|error| recovery_error("open recovery stdin", error))
    else {
        return;
    };
    let mut ticket = File::from(ticket);
    let Ok(identity) = ticket
        .metadata()
        .inspect_err(|error| recovery_error("stat recovery ticket", error))
    else {
        return;
    };
    let carry = runtime.join(CARRY_FILE);
    let unclaimed = || {
        fs::metadata(&carry)
            .is_ok_and(|meta| (meta.dev(), meta.ino()) == (identity.dev(), identity.ino()))
    };
    std::thread::sleep(RECOVERY_DELAY);
    if !unclaimed() {
        return;
    }
    let mut text = String::new();
    if let Err(error) = ticket
        .rewind()
        .and_then(|()| ticket.read_to_string(&mut text))
    {
        recovery_error("read recovery ticket", error);
        return;
    }
    let owed = airdrop_wifi::carried(&text);
    let card = runtime.join(CARD_FILE);
    let _locked = match handback_lock(&runtime) {
        Ok(lock) => lock,
        Err(error) => {
            recovery_error("lock handback for recovery", error);
            if unclaimed() && !owed.is_empty() {
                finish_restore(&owed, body, Some(&card));
            }
            return;
        }
    };
    if !unclaimed() {
        return;
    }
    if let Err(error) = fs::remove_file(&carry) {
        recovery_error("claim recovery ticket", error);
        finish_restore(&owed, body, Some(&card));
        return;
    }
    let want = runtime.join(WANT_FILE);
    let mut cut = false;
    let failed = airdrop_wifi_io::restore(&owed, &mut || {
        cut = want_held(&want);
        cut
    });
    if failed.is_empty() {
        return;
    }
    if cut {
        let remaining: Vec<_> = failed
            .into_iter()
            .map(|(connection, _)| connection)
            .collect();
        if write_carry(&carry, &remaining)
            .inspect_err(|error| recovery_error("write recovery carry", error))
            .is_ok()
        {
            return;
        }
    }
    show_card(body, Some(&card));
}
