// The pasted image on its way to its name: written in a private folder, and published from there without replacing.
use super::{io_message, unique};
use crate::backend::copyfile::landed::close_file;
use crate::backend::undo::privatedir::PrivateDir;
use crate::backend::undo::ItemIdentity;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

// A rename that loses a same-name race takes the next free name and tries again, up to this many landings.
const PASTE_LAND_TRIES: u32 = 1000;

// The image's name, the identity undo judges it by, and what stayed behind.
type Landed = (PathBuf, ItemIdentity, Option<String>);

struct Failed {
    msg: String,
    // The private folder and the destination take nothing from each other, so another folder may do.
    crossed: bool,
}

impl From<String> for Failed {
    fn from(msg: String) -> Failed {
        Failed {
            msg,
            crossed: false,
        }
    }
}

pub(super) fn place(dest: &Path, leaf: &str, bytes: &[u8]) -> Result<Landed, String> {
    let private = PrivateDir::within(dest, OsStr::new(leaf)).map_err(|e| temp_error(&e))?;
    match land(&private, dest, leaf, bytes) {
        Err(Failed { crossed: true, .. }) => {
            let inside = private.inside().map_err(|e| temp_error(&e))?;
            land(&inside, dest, leaf, bytes)
        }
        landed => landed,
    }
    .map_err(|failed| failed.msg)
}

fn land(private: &PrivateDir, dest: &Path, leaf: &str, bytes: &[u8]) -> Result<Landed, Failed> {
    let stays = |msg: &str, kept| Failed::from(format!("{msg}; the unfinished image was {kept}"));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o666)
        .open(private.item())
        .map_err(|e| temp_error(&e))?;
    // Read from the descriptor, so only the file created above is ever cleaned up.
    let made = private
        .identify(file.metadata())
        .map_err(|(e, kept)| stays(&temp_error(&e), kept))?;
    publish(private, file, &made, bytes, dest, leaf).map_err(|failed| {
        match private.discard(&made) {
            Ok(()) => failed,
            Err(kept) => stays(&failed.msg, kept),
        }
    })
}

// The item at a name, only while it is the one this paste created.
fn holds(path: &Path, made: &ItemIdentity) -> Result<ItemIdentity, String> {
    match path
        .symlink_metadata()
        .map(|meta| ItemIdentity::record(&meta))
    {
        Ok(there) if made.same_item(&there) => Ok(there),
        Ok(_) => Err("could not write a temp file: another item took its name".to_string()),
        Err(e) => Err(temp_error(&e)),
    }
}

// Writes the staged file and moves it to its name.
fn publish(
    private: &PrivateDir,
    mut file: File,
    made: &ItemIdentity,
    bytes: &[u8],
    dest: &Path,
    leaf: &str,
) -> Result<Landed, Failed> {
    file.write_all(bytes).map_err(|e| temp_error(&e))?;
    // A network drive can set the times at close, so the image is read closed and before anyone can see its name. It can
    // also say only there that it was full.
    close_file(file).map_err(|e| temp_error(&e))?;
    let wrote = holds(&private.item(), made)?;
    let mut target = dest.join(leaf);
    #[cfg(test)]
    crate::backend::opsreq::destdir::test_hook::passed(&target);
    for _ in 0..PASTE_LAND_TRIES {
        match private.publish(&target) {
            Ok(left) => {
                #[cfg(test)]
                crate::backend::opsreq::destdir::test_hook::passed(&target);
                // Only the rename's own ctime is taken over; anything else is an edit, and the image as written makes undo refuse it.
                let identity = match holds(&target, made) {
                    Ok(there) if wrote.unedited(&there) => there,
                    _ => wrote,
                };
                return Ok((target, identity, left));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                target = dest.join(unique(dest, leaf))
            }
            Err(e) => {
                return Err(Failed {
                    msg: format!("could not write {leaf}: {}", io_message(&e)),
                    crossed: private.crosses(&e),
                })
            }
        }
    }
    Err(format!("{leaf} is already there").into())
}

fn temp_error(e: &io::Error) -> String {
    format!("could not write a temp file: {}", io_message(e))
}
