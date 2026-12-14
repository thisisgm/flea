use super::{identity_changed, Chosen, Roots};
use crate::backend::{flashdesc, flashhelper};
use flashhelper::{OpenFail, OPEN_TIMEOUT};
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// A checked target owns the exact descriptor that passed the final identity check.
pub(crate) struct VerifiedTarget {
    file: File,
    bytes: u64,
}

impl VerifiedTarget {
    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }
}

pub(crate) enum TargetRefusal {
    Prepare(&'static str),
    Password(&'static str),
}

// Recheck the listing, require the daemon's verdict and exclusive open, then prove the returned descriptor.
pub(crate) fn verify_target(
    roots: &Roots,
    tables: (&str, &str),
    chosen: &Chosen,
    image: (&Path, u64),
    helper: &Path,
    cancel: &AtomicBool,
    spawned: &mut dyn FnMut(),
) -> Result<VerifiedTarget, TargetRefusal> {
    if identity_changed(
        roots,
        tables.0,
        tables.1,
        chosen,
        Some(image.0),
        Some(image.1),
    ) {
        return Err(TargetRefusal::Prepare("changed"));
    }
    // A cancel during prepare must end before the helper raises a password prompt.
    if cancel.load(Ordering::Relaxed) {
        return Err(TargetRefusal::Prepare("cancelled"));
    }
    if !flashhelper::confirm(helper, chosen.dev) {
        return Err(TargetRefusal::Prepare("helper"));
    }
    let file = open_target(helper, chosen, spawned).map_err(TargetRefusal::Password)?;
    flashdesc::check_descriptor(&file, chosen).map_err(TargetRefusal::Prepare)?;
    Ok(VerifiedTarget {
        file,
        bytes: chosen.bytes,
    })
}

// The descriptor behind a flash, or the flashdone word for why it never came; spawned runs once the helper is up.
fn open_target(
    path: &Path,
    chosen: &Chosen,
    spawned: &mut dyn FnMut(),
) -> Result<std::fs::File, &'static str> {
    match flashhelper::open_device(
        path,
        chosen.dev,
        chosen.serial,
        chosen.bytes,
        spawned,
        OPEN_TIMEOUT,
    ) {
        Ok(fd) => Ok(std::fs::File::from(fd)),
        Err(OpenFail::Denied) => Err("denied"),
        Err(OpenFail::Busy) => Err("busy"),
        Err(OpenFail::Changed) => Err("changed"),
        Err(OpenFail::Helper(e)) => {
            eprintln!("flea: the udisks helper failed ({e})");
            Err("helper")
        }
    }
}
