use super::devices::{container_name, hidden, is_locked_node, parse_devices};
use super::encrypted::{cannot_unlock, is_container};
use super::lsblk::parse_nodes;

fn body(fstype: &str, mount: &str) -> String {
    format!(
        r#"{{"blockdevices":[{{"name":"sdb2","path":"/dev/sdb2","label":"Backup","mountpoints":[{mount}],"rm":true,"size":64000000000,"type":"part","parttype":"53746f72-6167-11aa-aa11-00306543ecac","fstype":"{fstype}"}}]}}"#
    )
}

#[test]
fn a_filevault_partition_is_a_locked_row_in_any_case() {
    for fstype in ["cs_fvault2", "CS_FVAULT2"] {
        for unmounted in [false, true] {
            let rows = parse_devices(&body(fstype, "null"), unmounted);
            assert_eq!(rows.len(), 1, "{fstype}, unmounted={unmounted}");
            assert!(rows[0].locked, "{fstype} draws locked");
            assert_eq!(rows[0].glyph, "lock");
            assert_eq!(rows[0].label, "Backup");
        }
        let nodes = parse_nodes(&body(fstype, "null")).expect("fixture parses");
        assert!(is_locked_node(&nodes[0]) && !hidden(&nodes[0]));
        assert_eq!(
            container_name(&nodes[0]),
            "",
            "no cleartext child ever takes its name"
        );
    }
}

#[test]
fn filevault_is_locked_but_never_an_unlock_container() {
    assert!(cannot_unlock("cs_fvault2"));
    assert!(
        !is_container("cs_fvault2"),
        "nothing offers it a passphrase"
    );
    for other in [
        "crypto_LUKS",
        "BitLocker",
        "apfs",
        "hfsplus",
        "cs_fvault",
        "",
    ] {
        assert!(!cannot_unlock(other), "{other}");
    }
}
