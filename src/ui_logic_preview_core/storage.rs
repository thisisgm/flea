//! The storage a preview's load rules name for a mount, from its filesystem type and block device.

/// A network share, or an automount that may become one before it answers.
pub fn network(kind: &str) -> bool {
    crate::backend::netfs::is_network_fstype(kind) || kind == "autofs"
}

/// A USB or removable disk, from sysfs alone; `device` is the mount's major:minor.
pub fn usb(device: &str) -> bool {
    crate::backend::blockdev::usb_for(Some(device))
}
