//! Row access policy for folder-size walks: refuses autofs and remote mounts before stat.
use super::stat;
use crate::backend::extclass::refuses_folder_sizes;
use std::path::Path;

pub(crate) enum RowAccess {
    Refuse {
        size: u64,
    },
    Local {
        entry: Option<stat::Entry>,
        blind: bool,
    },
}

pub(crate) fn probe_row_access(path: &Path, mounts: &str) -> RowAccess {
    let by_path = crate::backend::mountinfo::mount_type_in(path, mounts);
    // Refuse autofs, GVFS shares/phones and lexical network mounts before stat::at hits them.
    if by_path.as_deref() == Some("autofs")
        || crate::backend::extclass::gvfs_class(path).is_some_and(refuses_folder_sizes)
        || by_path
            .as_deref()
            .is_some_and(crate::backend::netfs::is_network_fstype)
    {
        return RowAccess::Refuse { size: 0 };
    }
    let entry = stat::at(path);
    // A symlinked pane can spell another path, so its row's device is checked beside its lexical mount.
    let kinds = [
        by_path,
        entry
            .as_ref()
            .and_then(|meta| crate::backend::mountinfo::fstype_for_dev(meta.dev, mounts)),
    ];
    let automount = entry.as_ref().is_some_and(|meta| meta.automount)
        || kinds.iter().flatten().any(|kind| kind == "autofs");
    let remote = automount
        || kinds
            .iter()
            .flatten()
            .any(|kind| crate::backend::netfs::is_network_fstype(kind));
    if remote {
        let size = if automount {
            0
        } else {
            entry.map(|meta| meta.size).unwrap_or(0)
        };
        return RowAccess::Refuse { size };
    }
    let blind = kinds
        .iter()
        .flatten()
        .any(|kind| crate::backend::netfs::inotify_blind(kind));
    RowAccess::Local { entry, blind }
}
