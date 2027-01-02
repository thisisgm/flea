// Regression tests for downward byte floor rounding, distinct audio/file kinds, plural inflection, and inclusive floor copy.
use super::english;
use super::properties::*;
use crate::i18n::{I18n, Paths};
use std::path::Path;

fn catalog(code: &str) -> I18n {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    I18n::load_with_session(
        Paths {
            omarchy: root.join("nonexistent-omarchy"),
            language_file: root.join("nonexistent-language"),
            catalogs: vec![root.join("i18n")],
        },
        vec![
            ("LC_ALL".into(), format!("{code}.UTF-8")),
            ("LANG".into(), format!("{code}.UTF-8")),
            ("LANGUAGE".into(), code.into()),
        ],
    )
}

#[test]
fn partial_byte_floors_round_downward_while_completed_totals_round_to_nearest() {
    let i18n = english();
    let cases = [
        (999, "999 B", "999 B"),
        (1_099, "1.0 kB", "1.1 kB"),
        (1_100, "1.1 kB", "1.1 kB"),
        (4_096, "4.0 kB", "4.1 kB"),
        (999_999, "999.9 kB", "1.0 MB"),
        (1_000_000, "1.0 MB", "1.0 MB"),
    ];
    for (bytes, want_floor, want_exact) in cases {
        let partial_walk = Walk {
            bytes,
            items: 2,
            partial: true,
            done: true,
            observed: true,
        };
        let done_walk = Walk {
            bytes,
            items: 2,
            partial: false,
            done: true,
            observed: true,
        };
        let grouped = i18n.locale().format_u64(bytes);
        assert_eq!(
            size(&i18n, 0, Some(partial_walk)).value,
            format!("\u{2265} {want_floor} ({grouped} bytes)"),
            "single-folder floor for {bytes} must never overstate"
        );
        assert_eq!(
            size(&i18n, 0, Some(done_walk)).value,
            format!("{want_exact} ({grouped} bytes)"),
            "completed single-folder total keeps normal rounding for {bytes}"
        );

        let partial_sev = Several {
            bytes,
            partial: true,
            done: true,
            ..Several::default()
        };
        let done_sev = Several {
            bytes,
            partial: false,
            done: true,
            ..Several::default()
        };
        let sev_floor = several_pairs(&i18n, &partial_sev)
            .into_iter()
            .find(|p| p.name == Name::Own(Label::Combined))
            .unwrap();
        assert_eq!(sev_floor.line.value, format!("\u{2265} {want_floor}"));
        let sev_done = several_pairs(&i18n, &done_sev)
            .into_iter()
            .find(|p| p.name == Name::Own(Label::Combined))
            .unwrap();
        assert_eq!(
            sev_done.line.value,
            format!("{want_exact} ({grouped} bytes)")
        );
    }
}

#[test]
fn all_50_catalogs_distinguish_audio_from_file_inflect_plurals_and_use_inclusive_floors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
    let mut locales: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if !p.join("flea.json").is_file() {
                return None;
            }
            Some(p.file_name()?.to_str()?.to_string())
        })
        .collect();
    locales.sort();
    assert_eq!(locales.len(), 50);

    let mixed_audio_file = Several {
        kind_counts: vec![(KindBucket::Audio, 1), (KindBucket::File, 1)],
        bytes: 1_099,
        partial: true,
        done: true,
        ..Several::default()
    };
    let interrupted_walk = Walk {
        bytes: 1_099,
        items: 4,
        partial: true,
        done: true,
        observed: true,
    };

    for code in &locales {
        let cat = catalog(code);
        let pairs = several_pairs(&cat, &mixed_audio_file);
        let kinds = &pairs
            .iter()
            .find(|p| p.name == Name::Own(Label::Kinds))
            .unwrap()
            .line
            .value;
        let parts: Vec<&str> = kinds.split(", ").collect();
        assert_eq!(parts.len(), 2, "{code}: {kinds}");
        assert_ne!(
            parts[0], parts[1],
            "{code}: kinds_audio and kinds_file must be distinct: {kinds}"
        );

        let floor_contains = contains(&cat, Some(interrupted_walk)).unwrap().value;
        assert!(
            !floor_contains.contains('>')
                && !floor_contains.contains("초과")
                && !floor_contains.contains("มากกว่า")
                && !floor_contains.to_ascii_lowercase().contains("more than"),
            "{code}: contains_floor must be inclusive: {floor_contains}"
        );
    }

    // Italian: distinct audio/file and proper pluralization for 1 vs 2 folders.
    let it = catalog("it");
    let it_one = Several {
        kind_counts: vec![
            (KindBucket::Folder, 1),
            (KindBucket::Audio, 1),
            (KindBucket::File, 1),
        ],
        ..Several::default()
    };
    assert_eq!(
        several_pairs(&it, &it_one)[0].line.value,
        "1 cartella, 1 file audio, 1 file"
    );
    let it_two = Several {
        kind_counts: vec![(KindBucket::Folder, 2), (KindBucket::Image, 2)],
        ..Several::default()
    };
    assert_eq!(
        several_pairs(&it, &it_two)[0].line.value,
        "2 cartelle, 2 immagini"
    );

    // Russian: real CLDR one (1), few (2), many (5) pluralization through several_pairs.
    let ru = catalog("ru");
    for (n, want) in [
        (1, "1 папка, 1 аудиофайл, 1 файл"),
        (2, "2 папки, 2 аудиофайла, 2 файла"),
        (5, "5 папок, 5 аудиофайлов, 5 файлов"),
    ] {
        let sev = Several {
            kind_counts: vec![
                (KindBucket::Folder, n),
                (KindBucket::Audio, n),
                (KindBucket::File, n),
            ],
            ..Several::default()
        };
        assert_eq!(several_pairs(&ru, &sev)[0].line.value, want, "ru n={n}");
    }

    // Korean and Thai interrupted 4-item walks use inclusive wording.
    let ko = catalog("ko");
    assert_eq!(
        contains(&ko, Some(interrupted_walk)).unwrap().value,
        "항목 4개 이상"
    );
    let th = catalog("th");
    assert_eq!(
        contains(&th, Some(interrupted_walk)).unwrap().value,
        "\u{2265} 4 รายการ"
    );
}
