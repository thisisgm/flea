//! The kernel brcmfmac AWDL vendor command on its own Wi-Fi station.

use std::fs;
use std::io;
use std::path::Path;

use super::injection::AWDL_IFACE;
use super::netlink::{Attrs, Genl};
use super::rtnl::Rtnl;
use super::sys::{Ops, System};

const VENDOR: u8 = 103;
const VENDOR_ID: u16 = 195;
const VENDOR_SUBCMD: u16 = 196;
const VENDOR_DATA: u16 = 197;
const IFINDEX: u16 = 3;
const BROADCOM: u32 = 0x00_10_18;
const DCMD: u32 = 1;
const AWDL_INTERFACE: u32 = 2;
/// Inside a reply's vendor data: a piece of the buffer the firmware filled.
const REPLY_DATA: u16 = 2;

pub mod iovar;
pub mod wire;

pub fn station() -> io::Result<String> {
    System
        .wifi_interfaces()
        .into_iter()
        .find(|name| name != AWDL_IFACE && is_broadcom(name))
        .ok_or_else(|| io::Error::other("No brcmfmac Wi-Fi station was found."))
}

pub fn is_broadcom(name: &str) -> bool {
    System
        .driver(name)
        .is_some_and(|driver| driver.starts_with("brcmfmac"))
}

pub fn interface(station: &str, destroy: bool) -> io::Result<()> {
    if !is_broadcom(station) {
        return Err(io::Error::other("The brcmfmac station no longer exists."));
    }
    let index = System
        .index(station)
        .ok_or_else(|| io::Error::other("Missing Wi-Fi interface."))?;
    let mut args = Attrs::new();
    args.u32(IFINDEX, index)
        .u32(VENDOR_ID, BROADCOM)
        .u32(VENDOR_SUBCMD, AWDL_INTERFACE)
        .u32(VENDOR_DATA, u32::from(destroy));
    Genl::open("nl80211")?.request(VENDOR, 0, &args).map(drop)
}

pub fn native_index() -> Option<u32> {
    let path = Path::new("/sys/class/net/awdl0");
    if path.join("tun_flags").exists() {
        return None;
    }
    System.index(AWDL_IFACE)
}

pub fn flags(root: &Path) -> Option<u32> {
    let value = fs::read_to_string(root.join("sys/class/net/awdl0/flags")).ok()?;
    u32::from_str_radix(value.trim().trim_start_matches("0x"), 16).ok()
}

pub const FLAGS: u32 = (libc::IFF_UP | libc::IFF_PROMISC | libc::IFF_ALLMULTI) as u32;

pub fn set_flags(index: u32, flags: u32) -> io::Result<()> {
    Rtnl::open()?.change_flags(index, flags, FLAGS)
}

/// What undoing a native session asks of its interface.
pub trait Native {
    fn index(&self) -> Option<u32>;
    fn set_flags(&self, index: u32, flags: u32) -> io::Result<()>;
    /// Turns AWDL off in the firmware behind the interface.
    fn stop(&self, index: u32) -> io::Result<()>;
    fn destroy(&self, station: &str) -> io::Result<()>;
}

/// The real one.
pub struct Awdl0;

impl Native for Awdl0 {
    fn index(&self) -> Option<u32> {
        native_index()
    }

    fn set_flags(&self, index: u32, flags: u32) -> io::Result<()> {
        set_flags(index, flags)
    }

    fn stop(&self, index: u32) -> io::Result<()> {
        iovar::disable(&mut iovar::Kernel::open(index)?)
    }

    fn destroy(&self, station: &str) -> io::Result<()> {
        interface(station, true)
    }
}
