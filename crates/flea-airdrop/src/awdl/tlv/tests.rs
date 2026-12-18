use super::*;
use crate::awdl::election::Election;
use std::vec;

fn own_frame(mif: bool) -> Vec<u8> {
    let mac = MacAddr([2, 0, 0, 0, 0, 1]);
    let seq = Sequence::fixed(Channel(44));
    let mut e = Election::own(mac);
    e.master = MacAddr([2, 0, 0, 0, 0, 9]);
    e.sync = MacAddr([2, 0, 0, 0, 0, 9]);
    e.height = 1;
    e.master_metric = 522;
    e.master_counter = 393;
    let own = Own {
        addr: mac,
        name: "owly",
        devclass: devclass::MACOS,
        channel: 44,
        master_channel: Channel(44),
        next_tu: 20,
        aw_counter: 401,
        psf_interval_tu: 110,
        sequence: &seq,
        election: &e,
        ht: Some(HtCapabilities::ONE_STREAM),
    };
    let mut out = Vec::new();
    put_all(&mut out, &own, mif);
    out
}

// spec: AWDL-4
#[test]
fn our_tlvs_parse_back() {
    let body = own_frame(true);
    let kinds: Vec<u8> = tlvs(&body).map(|t| t.unwrap().kind).collect();
    assert_eq!(kinds, vec![4, 5, 18, 24, 6, 7, 16, 12, 21]);
    let a = Advert::parse(&body).unwrap();
    let sync = a.sync.unwrap();
    assert_eq!(
        (sync.next_tu, sync.aw_counter, sync.master_channel),
        (20, 401, 44)
    );
    assert_eq!(sync.master, MacAddr([2, 0, 0, 0, 0, 9]));
    let e = a.election.unwrap();
    assert!(a.election_v2);
    assert_eq!(e.sync, Some(MacAddr([2, 0, 0, 0, 0, 9])));
    assert_eq!((e.height, e.master_metric, e.master_counter), (1, 522, 393));
    assert_eq!(a.sequence, Some(Sequence::fixed(Channel(44))));
    assert_eq!(a.name.as_deref(), Some("owly"));
    assert_eq!(a.version, Some((VERSION, devclass::MACOS)));
    assert_eq!(a.ht, Some(HtCapabilities::ONE_STREAM));
    assert_eq!(a.data_path.unwrap().country, Some(*b"X0\0"));
    // PSFs leave out only the name.
    let psf = own_frame(false);
    let kinds: Vec<u8> = tlvs(&psf).map(|t| t.unwrap().kind).collect();
    assert_eq!(kinds, vec![4, 5, 18, 24, 6, 7, 12, 21]);
    let psf = Advert::parse(&psf).unwrap();
    assert_eq!((psf.name, psf.ht), (None, Some(HtCapabilities::ONE_STREAM)));
}

#[test]
fn owls_tlv_lengths() {
    let body = own_frame(true);
    let lens: Vec<usize> = tlvs(&body).map(|t| t.unwrap().value.len()).collect();
    // sync 33 + sequence 38 + 2, election 21, sequence 38 + 3,
    // election v2 40, service 9, HT 8, ARPA 4 + name, data path 15,
    // version 2.
    assert_eq!(lens, vec![73, 21, 41, 40, 9, 8, 8, 15, 2]);
}

// spec: AWDL-5
#[test]
fn zero_padding_is_accepted_and_anything_else_refused() {
    let version = [kind::VERSION, 2, 0, VERSION, devclass::IOS];
    for pad in [0, 1, 2, 3, 8] {
        let mut body = version.to_vec();
        body.extend(core::iter::repeat_n(0, pad));
        let a = Advert::parse(&body).unwrap_or_else(|e| panic!("{pad} zeros: {e}"));
        assert_eq!(a.version, Some((VERSION, devclass::IOS)));
    }
    let mut nonzero = version.to_vec();
    nonzero.extend([0, 1]);
    assert_eq!(Advert::parse(&nonzero), Err(Error::Truncated));
    let mut half = version.to_vec();
    half.extend([kind::VERSION, 2]);
    assert_eq!(Advert::parse(&half), Err(Error::Truncated));
    let mut long = version.to_vec();
    long.extend([kind::VERSION, 9, 0, 1]);
    assert_eq!(Advert::parse(&long), Err(Error::Truncated));
}

// spec: AWDL-6
#[test]
fn unknown_tlvs_are_skipped_by_length() {
    let mut body = vec![99, 4, 0, 1, 2, 3, 4, kind::BLOOM_FILTER, 1, 0, 7];
    body.extend([kind::VERSION, 2, 0, VERSION, devclass::IOS]);
    assert_eq!(
        Advert::parse(&body).unwrap().version,
        Some((VERSION, devclass::IOS))
    );
}

#[test]
fn version_1_election_gives_way_to_version_2() {
    let body = own_frame(false);
    // Only the v1 TLV: its sender syncs to itself.
    let v1: Vec<u8> = tlvs(&body)
        .map(Result::unwrap)
        .filter(|t| t.kind == kind::ELECTION_PARAMS)
        .flat_map(|t| {
            let mut b = vec![t.kind];
            b.extend((t.value.len() as u16).to_le_bytes());
            b.extend(t.value);
            b
        })
        .collect();
    let a = Advert::parse(&v1).unwrap();
    assert!(!a.election_v2);
    let e = a.election.unwrap();
    assert_eq!((e.sync, e.height, e.master_metric), (None, 1, 522));
}

#[test]
fn ht_masks_of_any_length() {
    let mut v = vec![0, 0, 0xce, 0x11, 0x1b, 0xff, 0xff, 0, 0];
    let ht = HtCapabilities::parse(&v).unwrap();
    assert_eq!(ht.rx_mcs, 0xffff);
    v.truncate(6);
    assert_eq!(HtCapabilities::parse(&v).unwrap().rx_mcs, 0xff);
    assert_eq!(HtCapabilities::ONE_STREAM.max_amsdu(), 3839);
    v.truncate(5);
    assert!(HtCapabilities::parse(&v).is_err());
}

#[test]
fn names_are_bounded() {
    let long = "x".repeat(100);
    let mut out = Vec::new();
    put_arpa(&mut out, &long);
    let t = tlvs(&out).next().unwrap().unwrap();
    assert_eq!(parse_arpa(t.value).unwrap().len(), NAME_MAX);
    assert_eq!(parse_arpa(&[3, 10, b'a']), Err(Error::Truncated));
}
