use super::{decode, encode, Doc, Entry, ItemIdentity, Step, StoredRedo, VERSION};
use crate::backend::{link::LinkKind, redo::Replay, trash, undostage::Staged};
use crate::error::FleaError;
use crate::jsondoc;
use proptest::prelude::*;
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

pub(in crate::backend) fn identity() -> impl Strategy<Value = ItemIdentity> {
    (
        any::<u64>(),
        any::<u64>(),
        any::<u64>(),
        prop_oneof![Just(0o100000), Just(0o040000), Just(0o120000)],
        any::<(i64, i64)>(),
        any::<(i64, i64)>(),
        proptest::option::of(any::<(u64, u32)>()),
    )
        .prop_map(|(dev, ino, len, kind, mtime, changed, born)| {
            ItemIdentity::from_parts(dev, ino, kind, len, mtime, changed, born)
        })
}

pub(in crate::backend) fn step() -> impl Strategy<Value = Step> {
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
            proptest::option::of(any::<u64>())
        )
            .prop_map(
                |(from, to, source, created, merge, rename_fat, manifest_nonce)| {
                    Step::Copied {
                        from,
                        to,
                        source,
                        created,
                        manifest: None,
                        manifest_nonce,
                        merge,
                        rename_fat,
                    }
                },
            ),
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
        (
            path(),
            "trash:///[a-z]{1,16}",
            proptest::collection::vec("trash:///[a-z]{1,16}", 0..4),
            "[0-9T:-]{0,24}",
            proptest::option::of(identity().prop_map(Box::new))
        )
            .prop_map(|(original, uri, before, trashed_at, folder)| Step::Trashed(
                trash::Entry {
                    original,
                    uri,
                    before,
                    trashed_at,
                    folder,
                }
            )),
        (
            path(),
            any::<u32>(),
            any::<u32>(),
            any::<u64>(),
            any::<u64>(),
            proptest::option::of(any::<(u64, u32)>()),
            proptest::option::of(any::<u64>())
        )
            .prop_map(
                |(path, before, after, dev, ino, born, generation)| Step::Mode {
                    path,
                    before,
                    after,
                    dev,
                    ino,
                    born,
                    generation,
                },
            ),
        (
            path(),
            proptest::option::of(proptest::collection::vec(any::<u8>(), 0..12)),
            proptest::option::of(proptest::collection::vec(any::<u8>(), 0..12)),
            any::<u64>(),
            any::<u64>(),
            proptest::option::of(any::<(u64, u32)>()),
            proptest::option::of(any::<u64>())
        )
            .prop_map(
                |(path, before, after, dev, ino, born, generation)| Step::Tags {
                    path,
                    before,
                    after,
                    dev,
                    ino,
                    born,
                    generation,
                }
            ),
    ]
}

pub(in crate::backend) fn entry() -> impl Strategy<Value = Entry> {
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
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn journal_records_round_trip(
        entries in proptest::collection::vec(entry(), 1..5),
        redo_step in step(),
        parent in path(),
        id in identity(),
        folder in proptest::option::of(identity()),
        error in "[a-z0-9 ]{1,40}",
        push_gen in any::<u64>(),
        job_gen in any::<u64>(),
    ) {
        let redo = vec![
            StoredRedo::Ok(Replay::from_steps(
                "redo".into(),
                vec![(redo_step, Some(id.clone()), Some((parent, id)), folder)],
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
        wrong_kind in "invalid-[a-z]{4,16}",
    ) {
        let noise: String = noise.into_iter().collect();
        let _ = decode(&noise);
        let journal = |kind: &str| {
            format!(
                r#"{{"v":{VERSION},"gen":1,"jobGen":2,"undo":[{{"op":"undo","steps":[{{"k":"{kind}","path":"/journal/item"}}]}}],"redo":[]}}"#,
            )
        };
        prop_assert!(decode(&journal("c")).is_some());
        let malformed = journal(&wrong_kind);
        prop_assert!(decode(&malformed).is_none());
    }

    #[test]
    fn trimming_keeps_the_longest_suffix_that_fits(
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
        let dropped = original.undo.len() - kept.undo.len();
        if dropped > 0 {
            let longer = doc(
                original.undo[dropped - 1..].to_vec(),
                vec![],
                original.push_gen,
                original.job_gen,
            );
            prop_assert!(Staged::new(&longer).len() > cap);
        }
        staged.trim_to(cap);
        prop_assert_eq!(staged.text(), text);
        staged.trim_to(minimum - 1);
        prop_assert!(!staged.fits(minimum - 1));
        let oversized = decode(&staged.text()).expect("newest record is preserved");
        prop_assert_eq!(oversized.undo.as_slice(), &[original.undo.last().expect("newest").clone()]);
    }
}
