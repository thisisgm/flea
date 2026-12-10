use super::*;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4445_5409),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn a_nul_free_name_keeps_its_exact_bytes(raw in proptest::collection::vec(
        (1u8..=255).prop_map(|byte| if byte == b'/' { b'_' } else { byte }),
        1..256,
    )) {
        for bytes in [&raw[..], &[raw.as_slice(), b"\xff"].concat()] {
            let wire = name_text(bytes);
            let raw_name = OsStr::from_bytes(bytes);
            let raw_path = Path::new(raw_name);
            let path_wire = path_text(raw_path);
            let name = text_name(&wire);
            let wire_view = view(&wire);
            let raw_view = view(raw_name);
            let arg = args([&wire]).next();
            prop_assert_eq!(&wire, &path_wire);
            prop_assert_eq!(name.as_bytes(), bytes);
            prop_assert_eq!(wire_view.as_os_str().as_bytes(), bytes);
            prop_assert_eq!(raw_view.as_os_str().as_bytes(), bytes);
            prop_assert_eq!(arg.as_deref(), Some(raw_name));
            prop_assert_eq!(display(&wire), String::from_utf8_lossy(bytes));
            prop_assert!(!is_refused(&wire));
        }
    }

    #[test]
    fn a_raw_path_round_trips_or_keeps_a_rejected_nul(
        raw in proptest::collection::vec(any::<u8>(), 0..256),
    ) {
        for bytes in [&raw[..], &[raw.as_slice(), b"\0"].concat()] {
            let wire = path_text(Path::new(OsStr::from_bytes(bytes)));
            prop_assert_eq!(is_refused(&wire), bytes.contains(&0));
            prop_assert!(!display(&wire).contains('\0'));
            if !bytes.contains(&0) {
                let path = text_path(&wire);
                prop_assert_eq!(path.as_os_str().as_bytes(), bytes);
            }
        }
    }
}
