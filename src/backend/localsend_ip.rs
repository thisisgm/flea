use std::collections::HashSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::raw::{c_char, c_uint, c_void};
use std::ptr;

const AF_INET: u16 = 2;
const AF_INET6: u16 = 10;

#[repr(C)]
struct IfAddrs {
    next: *const IfAddrs,
    name: *const c_char,
    flags: c_uint,
    addr: *const u16,
    netmask: *const c_void,
    destination: *const c_void,
    data: *const c_void,
}

#[repr(C)]
struct SockAddrV4 {
    family: u16,
    port: u16,
    address: [u8; 4],
}

#[repr(C)]
struct SockAddrV6 {
    family: u16,
    port: u16,
    flow: u32,
    address: [u8; 16],
    scope: u32,
}

unsafe extern "C" {
    fn getifaddrs(list: *mut *const IfAddrs) -> i32;
    fn freeifaddrs(list: *const IfAddrs);
}

pub(super) fn local_ips() -> io::Result<HashSet<IpAddr>> {
    let mut list = ptr::null();
    let mut ips = HashSet::new();
    // SAFETY: On success getifaddrs keeps the list and its aligned non-null sockaddrs valid until freeifaddrs; the family picks the matching C layout.
    unsafe {
        if getifaddrs(&mut list) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut entry = list;
        while let Some(interface) = entry.as_ref() {
            match interface.addr.as_ref().copied() {
                Some(AF_INET) => {
                    ips.insert(
                        Ipv4Addr::from((*interface.addr.cast::<SockAddrV4>()).address).into(),
                    );
                }
                Some(AF_INET6) => {
                    let ip = Ipv6Addr::from((*interface.addr.cast::<SockAddrV6>()).address);
                    ips.insert(IpAddr::from(ip).to_canonical());
                }
                _ => {}
            }
            entry = interface.next;
        }
        freeifaddrs(list);
    }
    Ok(ips)
}

#[cfg(test)]
#[test]
fn address_families_match_libc() {
    assert_eq!(i32::from(AF_INET), libc::AF_INET);
    assert_eq!(i32::from(AF_INET6), libc::AF_INET6);
}
