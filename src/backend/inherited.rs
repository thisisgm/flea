// What a folder gives each item made in it: its group, when it is setgid, and its default access list.
use crate::backend::copyfile::held_path;
use rustix::buffer::spare_capacity;
use rustix::fs::{fremovexattr, fsetxattr, getxattr, XattrFlags};
use rustix::io::Errno;
use std::ffi::CStr;
use std::fs::{File, Permissions};
use std::io;
use std::os::unix::fs::{fchown, MetadataExt, PermissionsExt};

const DEFAULT_ACL: &CStr = c"system.posix_acl_default";
// The kernel's own cap on one attribute's value.
const MAX_LIST: usize = 65536;
const SETGID: u32 = 0o2000;

fn default_list(folder: &File) -> io::Result<Option<Vec<u8>>> {
    let mut list = Vec::with_capacity(MAX_LIST);
    // Asked by the descriptor's path, because fgetxattr refuses one that was opened without read access.
    match getxattr(held_path(folder), DEFAULT_ACL, spare_capacity(&mut list)) {
        Ok(_) => Ok(Some(list)),
        // The folder has no such list, or its drive keeps none.
        Err(Errno::NODATA | Errno::OPNOTSUPP) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn set_default_list(folder: &File, list: Option<&[u8]>) -> io::Result<()> {
    match list {
        Some(list) => fsetxattr(folder, DEFAULT_ACL, list, XattrFlags::empty())?,
        None => fremovexattr(folder, DEFAULT_ACL)?,
    }
    Ok(())
}

// Makes `to`, a folder of mode `mode`, give new items what `from` gives its own, or says why it cannot.
pub(super) fn copy(from: &File, to: &File, mode: u32) -> io::Result<()> {
    let list = default_list(from)?;
    if list != default_list(to)? {
        set_default_list(to, list.as_deref())?;
    }
    let (gives, has) = (from.metadata()?, to.metadata()?);
    let setgid = gives.mode() & SETGID;
    if setgid != 0 && gives.gid() != has.gid() {
        fchown(to, None, Some(gives.gid()))?;
    }
    if setgid != has.mode() & SETGID {
        to.set_permissions(Permissions::from_mode(mode | setgid))?;
    }
    // The kernel drops the bit without a word for a group this user is not in.
    if to.metadata()?.mode() & SETGID == setgid {
        return Ok(());
    }
    Err(io::ErrorKind::PermissionDenied.into())
}
