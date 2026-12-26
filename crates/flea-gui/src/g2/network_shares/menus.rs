//! Network rail menu rows go through the shared menu primitive and resolve stable keys at activation.
use flea::ui_logic_context_menus::{Entry, Text};
use flea::ui_logic_device_rail::{
    menu::{rail_menu, RailAction},
    RailEntry,
};

pub enum Open {
    Direct { path: String, origin: u64 },
    Remote(super::mount::Request),
}
pub fn activate(entry: &RailEntry, origin: u64) -> Open {
    if !entry.path.is_empty() {
        return Open::Direct {
            path: entry.path.clone(),
            origin,
        };
    }
    Open::Remote(super::mount::Request {
        id: 0,
        uri: entry.uri.clone(),
        label: entry.label.clone(),
        origin,
        mounted: entry.mounted,
        authenticated: false,
        password: crate::g2::device_rail::secret::Secret::new(),
        remember: false,
    })
}

/// A FUSE filesystem as the mount table names it: bare `fuse`, or `fuse.` and its helper.
fn fuse(fstype: &str) -> bool {
    let fstype = fstype.to_ascii_lowercase();
    fstype == "fuse" || fstype.starts_with("fuse.")
}

/// FUSE 3's helper, or FUSE 2's on a system that installs only that one.
fn fusermount(find: impl Fn(&std::ffi::OsStr) -> Option<std::path::PathBuf>) -> &'static str {
    if find("fusermount3".as_ref()).is_none() && find("fusermount".as_ref()).is_some() {
        "fusermount"
    } else {
        "fusermount3"
    }
}

pub fn unmount(
    entry: &RailEntry,
    gio_listing: &str,
) -> Option<crate::g2::device_rail::process::Job> {
    if !entry.mounted || entry.kind != flea::ui_logic_device_rail::Kind::Share {
        return None;
    }
    let argv = if fuse(&entry.fstype) {
        if !super::validate::valid_mount_path(&entry.path) {
            return None;
        }
        vec![
            fusermount(flea::runtime_program::find).into(),
            "-u".into(),
            "--".into(),
            entry.path.clone(),
        ]
    } else {
        vec![
            "gio".into(),
            "mount".into(),
            "-u".into(),
            "--".into(),
            super::validate::release_identity(entry, gio_listing)?,
        ]
    };
    Some(crate::g2::device_rail::process::Job::c_locale(argv))
}

pub fn rows(entry: &RailEntry) -> Vec<Entry> {
    rail_menu(entry)
        .iter()
        .map(|row| {
            if row.action().is_none() {
                return Entry::separator();
            }
            let (id, key, glyph) = match row.action() {
                Some(RailAction::Rename) => ("rename", "network.rename", "rename"),
                Some(RailAction::EditPlace) => ("editPlace", "network.edit_address", "sliders"),
                Some(RailAction::Remove) => ("remove", "network.remove", "minus"),
                Some(RailAction::Unmount) => ("unmount", "device.menu.unmount", "drive"),
                _ => ("open", "device.menu.open", "folder-open"),
            };
            Entry::row(id, Text::Key(key), glyph)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{fuse, fusermount};

    #[test]
    fn l8_a_bare_or_capitalised_fuse_type_is_fuse_and_a_lookalike_is_not() {
        for fstype in ["fuse", "FUSE", "fuse.rclone", "Fuse.sshfs"] {
            assert!(fuse(fstype), "{fstype}");
        }
        for fstype in ["fuseblk", "cifs", "nfs4", ""] {
            assert!(!fuse(fstype), "{fstype}");
        }
    }

    #[test]
    fn l8_fuse_2_only_systems_release_with_its_own_helper() {
        let installed = |names: &'static [&'static str]| {
            move |name: &std::ffi::OsStr| {
                names
                    .iter()
                    .any(|installed| name == *installed)
                    .then(|| name.into())
            }
        };
        assert_eq!(fusermount(installed(&["fusermount"])), "fusermount");
        assert_eq!(
            fusermount(installed(&["fusermount", "fusermount3"])),
            "fusermount3"
        );
        assert_eq!(fusermount(installed(&[])), "fusermount3");
    }
}
