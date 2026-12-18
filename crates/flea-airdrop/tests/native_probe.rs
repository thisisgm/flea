use std::fs;

use flea_airdrop::radio::native_brcm::{probe, NativeStatus};

#[test]
fn native_link_must_be_up_with_a_ready_address() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let iface = root.join("sys/class/net/awdl0");
    let brcm = root.join("sys/module/brcmfmac/parameters");
    fs::create_dir_all(&brcm).unwrap();
    fs::write(brcm.join("awdl"), "1\n").unwrap();
    assert_eq!(probe(root), NativeStatus::Waiting);

    fs::create_dir_all(&iface).unwrap();
    fs::create_dir_all(root.join("proc/net")).unwrap();
    fs::write(iface.join("flags"), "0x1003\n").unwrap();
    fs::write(iface.join("ifindex"), "9\n").unwrap();
    fs::write(iface.join("address"), "86:08:04:8a:2b:f4\n").unwrap();
    fs::write(
        root.join("proc/net/if_inet6"),
        "fe80000000000000840804fffe8a2bf4 09 40 20 40 awdl0\n",
    )
    .unwrap();
    assert_eq!(probe(root), NativeStatus::Waiting);
    fs::write(
        root.join("proc/net/if_inet6"),
        "fe80000000000000840804fffe8a2bf4 09 40 20 80 awdl0\n",
    )
    .unwrap();
    let NativeStatus::Ready(link) = probe(root) else {
        panic!("native interface should be ready");
    };
    assert_eq!(link.index, 9);
    assert_eq!(link.address.to_string(), "fe80::8408:4ff:fe8a:2bf4");
    fs::write(iface.join("tun_flags"), "0x1002\n").unwrap();
    assert_eq!(probe(root), NativeStatus::Absent);
    fs::write(brcm.join("awdl"), "0\n").unwrap();
    assert_eq!(probe(root), NativeStatus::Disabled);
}
