use super::*;
use crate::proto::mdns::{Service, RECEIVER_FLAGS};
use crate::radio::brcm::iovar::fake::{operations, table};

const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);
const PHONE: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);
const MAC: MacAddr = MacAddr([0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34]);

fn found(table: &[u8]) -> Vec<(MacAddr, Option<i8>)> {
    let peers = advertisers(table, OWN);
    peers
        .into_iter()
        .map(|peer| (peer.mac, peer.rssi))
        .collect()
}

#[test]
fn a_command_carries_its_header_then_the_named_buffer() {
    let words = |bytes: &[u8]| -> Vec<u32> {
        let (words, _) = bytes[..20].as_chunks::<4>();
        words.iter().map(|word| u32::from_ne_bytes(*word)).collect()
    };
    let read = get("awdl_advertisers", 1024);
    assert_eq!(words(&read), [262, 1024, 20, 0, 0]);
    assert_eq!(&read[20..], b"awdl_advertisers\0");
    // The driver sends the firmware only as many bytes as the length says.
    assert_eq!(words(&get("awdl", 4)), [262, 5, 20, 0, 0]);
    let write = set("awdl", &1_u32.to_le_bytes());
    assert_eq!(words(&write), [263, 9, 20, 1, 0]);
    assert_eq!(&write[20..], b"awdl\0\x01\0\0\0");
}

#[test]
fn advertisers_give_each_peers_address_signal_and_link_local() {
    let peers = advertisers(&table(&[(PHONE, -48), (MAC, -71)]), OWN);
    assert_eq!(peers.len(), 2);
    assert_eq!((peers[0].mac, peers[0].rssi), (PHONE, Some(-48)));
    assert_eq!((peers[1].mac, peers[1].rssi), (MAC, Some(-71)));
    assert_eq!(
        peers[0].mac.link_local().to_string(),
        "fe80::11:22ff:fe33:4455"
    );
    assert_eq!(
        peers[1].mac.link_local().to_string(),
        "fe80::98bc:deff:fef0:1234"
    );
    // The signal is at byte 6 of a node, and its address at byte 28.
    let mut raw = vec![0; 64];
    raw[2] = 60;
    raw[4 + 6] = 0xd0;
    raw[4 + 28..4 + 34].copy_from_slice(&PHONE.0);
    assert_eq!(found(&raw), [(PHONE, Some(-48))]);
}

#[test]
fn advertisers_drop_empty_group_own_and_repeated_addresses() {
    let nodes = [
        (MacAddr([0; 6]), -40),
        (MacAddr::BROADCAST, -40),
        (MacAddr([0x01, 0, 0x5e, 0, 0, 1]), -40),
        (OWN, -40),
        (PHONE, 0),
        (PHONE, -40),
    ];
    assert_eq!(found(&table(&nodes)), [(PHONE, None)]);
}

#[test]
fn a_truncated_advertisers_table_keeps_only_whole_nodes() {
    let whole = table(&[(PHONE, -48), (MAC, -71)]);
    for len in 0..64 {
        assert!(found(&whole[..len]).is_empty(), "{len}");
    }
    for len in 64..124 {
        assert_eq!(found(&whole[..len]), [(PHONE, Some(-48))], "{len}");
    }
    assert_eq!(found(&whole).len(), 2);
    // A length past the reply reads no further than the reply.
    let mut long = whole.clone();
    long[2..4].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(found(&long).len(), 2);
}

#[test]
fn the_table_length_reads_in_nodes_bytes_or_bytes_with_the_header() {
    let mut reply = table(&[(PHONE, -48), (MAC, -71)]);
    // What follows the table in the reply is not a node.
    reply.extend_from_slice(&table(&[(OWN, -1), (MacAddr([2; 6]), -1)])[4..]);
    for len in [2_u16, 120, 124] {
        reply[2..4].copy_from_slice(&len.to_le_bytes());
        assert_eq!(found(&reply).len(), 2, "{len}");
    }
    reply[2..4].copy_from_slice(&[0, 0]);
    assert!(found(&reply).is_empty());
}

#[test]
fn registered_peers_read_past_their_channel_sequences() {
    let mut reply = operations(&[PHONE, MAC, OWN]);
    assert_eq!(registered(&reply), (vec![PHONE, MAC, OWN], true));
    // What follows the table in the reply is not a node.
    reply.extend_from_slice(&[7; 40]);
    assert_eq!(registered(&reply), (vec![PHONE, MAC, OWN], true));
    assert_eq!(registered(&[0, 0]), (vec![], true));
}

#[test]
fn a_registered_table_cut_short_never_reads_as_all_of_it() {
    // MAC's node ends in a channel sequence, so the cuts fall in one too.
    let whole = operations(&[PHONE, MAC]);
    for len in 0..whole.len() {
        let (macs, all) = registered(&whole[..len]);
        assert!(!all && !macs.contains(&MAC), "{len}");
    }
    // The cut can also be in the length the firmware gives.
    let mut short = whole.clone();
    for len in (1..whole.len() as u16 - 2).filter(|len| *len != 12) {
        short[..2].copy_from_slice(&len.to_le_bytes());
        assert!(!registered(&short).1, "{len}");
    }
    let mut runaway = operations(&[PHONE]);
    runaway[12..14].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(registered(&runaway), (vec![], false));
}

#[test]
fn a_peer_is_added_with_one_ht_element_and_deleted_by_address() {
    let add = peer_add(PHONE);
    assert_eq!(add.len(), 37);
    assert_eq!(add[..2], [0, 0]);
    assert_eq!(add[2..8], PHONE.0);
    assert_eq!(add[8..11], [1, 45, 26]);
    assert_eq!(add[11..15], [0x2c, 0, 0x17, 0xff]);
    assert!(add[15..].iter().all(|byte| *byte == 0));
    assert_eq!(peer_del(PHONE), [0, 1, 2, 0x11, 0x22, 0x33, 0x44, 0x55, 0]);
}

#[test]
fn the_service_payload_holds_the_ptr_srv_and_txt_records() {
    let service = Service {
        instance: "ab12".into(),
        host: "flea".into(),
        port: 8770,
        addr: OWN.link_local(),
        flags: RECEIVER_FLAGS,
    };
    let tlvs = service_tlvs(&service.records());
    let mut ptr = vec![2, 45, 0, 17, 0];
    ptr.extend_from_slice(b"\x08_airdrop\x04_tcp\xc0\x0c\x0c");
    ptr.extend_from_slice(&[21, 0, 0, 0]);
    ptr.extend_from_slice(b"\x04ab12\x08_airdrop\x04_tcp\xc0\x0c");
    ptr[1] = (ptr.len() - 3) as u8;
    assert_eq!(tlvs[..ptr.len()], ptr);
    let mut srv = vec![22, 0];
    srv.extend_from_slice(b"\x04ab12\x08_airdrop\x04_tcp\xc0\x0c\x21");
    srv.extend_from_slice(&[13, 0, 0, 0, 0, 0, 0, 0, 0x22, 0x42]);
    srv.extend_from_slice(b"\x04flea\xc0\x0c");
    let at = ptr.len();
    assert_eq!(tlvs[at..at + 3], [2, srv.len() as u8, 0]);
    assert_eq!(tlvs[at + 3..at + 3 + srv.len()], srv);
    let read = crate::awdl::tlv::tlvs(&tlvs);
    let kinds: Vec<_> = read.map(|tlv| tlv.unwrap().kind).collect();
    assert_eq!(kinds, [2, 2, 2], "the address needs no record");
    assert!(tlvs.ends_with(b"\x0a\0\0\0\x09flags=137"));

    let headed = with_header(&tlvs);
    let len = (tlvs.len() + 4) as u16;
    assert_eq!(
        headed[..4],
        [4, 0, len.to_le_bytes()[0], len.to_le_bytes()[1]]
    );
    assert_eq!(headed[4..], tlvs);
    assert_eq!(with_header(&[]), [4, 0, 4, 0]);
}
