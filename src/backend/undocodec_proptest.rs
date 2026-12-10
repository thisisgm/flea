use super::{decode, encode, Doc, Entry, ItemIdentity, Step, StoredRedo, VERSION};
use crate::backend::{link::LinkKind, redo::Replay, trash, undostage::Staged};
use crate::error::FleaError;
use crate::jsondoc::{self, Json};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

fn path() -> impl Strategy<Value = PathBuf> {
    proptest::collection::vec(1u8..=255, 1..40).prop_map(|bytes| {
        let mut path = b"/journal/item-".to_vec();
        path.extend(bytes);
        PathBuf::from(OsString::from_vec(path))
    })
}

fn identity() -> impl Strategy<Value = ItemIdentity> {
    (
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        any::<(i64, i64)>(),
    )
        .prop_map(|(dev, ino, len, time)| {
            ItemIdentity::from_parts(dev, ino, 0o100000, len, time, time, None)
        })
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        path().prop_map(|path| Step::Created { path }),
        (path(), identity()).prop_map(|(path, identity)| Step::MadeFile { path, identity }),
        (path(), identity()).prop_map(|(path, identity)| Step::MadeDir { path, identity }),
        (path(), any::<u32>()).prop_map(|(path, mode)| Step::RemovedEmptyDir { path, mode }),
        (path(), path(), identity(), identity(), any::<bool>()).prop_map(
            |(from, to, before, after, rename_fat)| Step::Moved {
                from,
                to,
                before,
                after,
                rename_fat,
            },
        ),
        (
            path(),
            path(),
            identity(),
            identity(),
            any::<bool>(),
            any::<bool>(),
            any::<u64>()
        )
            .prop_map(|(from, to, source, created, merge, rename_fat, nonce)| {
                Step::Copied {
                    from,
                    to,
                    source,
                    created,
                    manifest: None,
                    manifest_nonce: Some(nonce),
                    merge,
                    rename_fat,
                }
            },),
        (
            path(),
            path(),
            identity(),
            prop_oneof![
                Just(LinkKind::Absolute),
                Just(LinkKind::Hard),
                Just(LinkKind::Relative)
            ]
        )
            .prop_map(|(path, source, identity, kind)| Step::Linked {
                path,
                identity,
                source,
                kind
            }),
        (path(), "trash:///[a-z]{1,16}").prop_map(|(original, uri)| Step::Trashed(trash::Entry {
            original,
            uri,
            before: Vec::new(),
            trashed_at: String::new(),
        })),
        (
            path(),
            any::<u32>(),
            any::<u32>(),
            any::<u64>(),
            any::<u64>()
        )
            .prop_map(|(path, before, after, dev, ino)| Step::Mode {
                path,
                before,
                after,
                dev,
                ino,
                born: None,
                generation: None,
            },),
        (path(), proptest::collection::vec(any::<u8>(), 0..12)).prop_map(|(path, bytes)| {
            Step::Tags {
                path,
                before: None,
                after: Some(bytes),
                dev: 1,
                ino: 2,
                born: Some((3, 4)),
                generation: Some(5),
            }
        },),
    ]
}

fn entry() -> impl Strategy<Value = Entry> {
    ("[a-z]{1,24}", proptest::collection::vec(step(), 1..4))
        .prop_map(|(op, steps)| Entry { op, steps })
}

fn doc(undo: Vec<Entry>, redo: Vec<StoredRedo>, push_gen: u64, job_gen: u64) -> Doc {
    Doc {
        undo,
        redo,
        push_gen,
        job_gen,
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4445_5409),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn journal_records_round_trip(
        entries in proptest::collection::vec(entry(), 1..5),
        redo_step in step(),
        parent in path(),
        id in identity(),
        error in "[a-z0-9 ]{1,40}",
        push_gen in any::<u64>(),
        job_gen in any::<u64>(),
    ) {
        let redo = vec![
            StoredRedo::Ok(Replay::from_steps(
                "redo".into(),
                vec![(redo_step, Some(id.clone()), Some((parent, id)))],
            )),
            StoredRedo::Err(FleaError { where_: "redo".into(), path: "/journal".into(), msg: error }),
        ];
        let original = doc(entries, redo, push_gen, job_gen);
        let encoded = encode(&original);
        let text = Staged::new(&original).text();
        let decoded = decode(&text).expect("staged journal decodes");
        prop_assert_eq!(&decoded.undo, &original.undo);
        prop_assert_eq!(encode(&decoded), encoded.clone());
        prop_assert_eq!(jsondoc::parse(&text).expect("staged JSON"), encoded);
    }

    #[test]
    fn malformed_journals_are_rejected(
        noise in proptest::collection::vec(any::<char>(), 0..128),
        wrong_kind in "[a-z]{4,16}",
    ) {
        let noise: String = noise.into_iter().collect();
        let _ = decode(&noise);
        let malformed = format!(
            r#"{{"v":{VERSION},"undo":[{{"op":"undo","steps":[{{"k":"{wrong_kind}"}}]}}],"redo":[]}}"#,
        );
        prop_assert_eq!(jsondoc::parse(&malformed).ok().and_then(|v| v.get("v").cloned()), Some(Json::Num(VERSION.to_string())));
        prop_assert!(decode(&malformed).is_none());
    }

    #[test]
    fn trimming_preserves_a_suffix_and_fits_when_the_newest_fits(
        entries in proptest::collection::vec(entry(), 2..7),
        extra in 0u64..2000,
    ) {
        let newest = &entries[entries.len() - 1];
        let minimum = Staged::new(&doc(vec![newest.clone()], vec![], 12, 34)).len();
        let cap = minimum + extra;
        let original = doc(entries, vec![], 12, 34);
        let mut staged = Staged::new(&original);
        staged.trim_to(cap);
        let text = staged.text();
        prop_assert!(staged.fits(cap));
        prop_assert_eq!(staged.len(), text.len() as u64);
        let kept = decode(&text).expect("trimmed journal decodes");
        prop_assert_eq!((kept.push_gen, kept.job_gen), (12, 34));
        prop_assert!(!kept.undo.is_empty());
        prop_assert!(original.undo.ends_with(&kept.undo));
        staged.trim_to(cap);
        prop_assert_eq!(staged.text(), text);
        staged.trim_to(minimum - 1);
        prop_assert!(!staged.fits(minimum - 1));
        let oversized = decode(&staged.text()).expect("newest record is preserved");
        prop_assert_eq!(oversized.undo.as_slice(), &[original.undo.last().expect("newest").clone()]);
    }
}
