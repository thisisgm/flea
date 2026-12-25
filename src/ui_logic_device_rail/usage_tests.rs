use super::usage::DriveUsage;
use crate::i18n::{I18n, Paths};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "flea-usage-i18n-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn zero_blocks_reports_none() {
    assert_eq!(DriveUsage::from_blocks(0, 0), None);
    assert_eq!(DriveUsage::from_blocks(10, 0), None);
}

#[test]
fn normal_and_boundary_block_ratios_round_cleanly() {
    let i18n = crate::i18n::test_catalogs::english();

    let empty = DriveUsage::from_blocks(1000, 1000).unwrap();
    assert_eq!(empty.percent(), 0);
    assert_eq!(empty.fraction(), 0.0);
    assert!(!empty.is_warning());
    assert_eq!(empty.format_percent(&i18n), "0%");

    let mid = DriveUsage::from_blocks(360, 1000).unwrap();
    assert_eq!(mid.percent(), 64);
    assert!((mid.fraction() - 0.64).abs() < 1e-6);
    assert!(!mid.is_warning());
    assert_eq!(mid.format_percent(&i18n), "64%");

    let full = DriveUsage::from_blocks(0, 1000).unwrap();
    assert_eq!(full.percent(), 100);
    assert_eq!(full.fraction(), 1.0);
    assert!(full.is_warning());
    assert_eq!(full.format_percent(&i18n), "100%");
}

#[test]
fn format_percent_uses_localized_progress_percent_catalog() {
    let root = FixtureDir::new();
    std::fs::create_dir_all(root.0.join("omarchy/default/i18n")).unwrap();
    std::fs::write(
        root.0.join("omarchy/default/i18n/locales.json"),
        r#"{"en":{},"fr":{"name":"Français"},"tr":{"name":"Türkçe"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.0.join("catalog/fr")).unwrap();
    std::fs::write(
        root.0.join("catalog/fr/flea.json"),
        r#"{"progress.percent":"%1 %"}"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.0.join("catalog/tr")).unwrap();
    std::fs::write(
        root.0.join("catalog/tr/flea.json"),
        r#"{"progress.percent":"%%1"}"#,
    )
    .unwrap();
    std::fs::write(root.0.join("language"), "fr").unwrap();

    let paths = || Paths {
        omarchy: root.0.join("omarchy"),
        language_file: root.0.join("language"),
        catalogs: vec![
            root.0.join("catalog"),
            crate::i18n::test_catalogs::english_only(),
        ],
    };
    let mid = DriveUsage::from_percent(64);
    assert_eq!(mid.format_percent(&I18n::load(paths())), "64 %");
    std::fs::write(root.0.join("language"), "tr").unwrap();
    assert_eq!(mid.format_percent(&I18n::load(paths())), "%64");
}

#[test]
fn bavail_exceeding_blocks_clamps_to_zero_without_underflow() {
    let clamped = DriveUsage::from_blocks(1200, 1000).unwrap();
    assert_eq!(clamped.percent(), 0);
    assert_eq!(clamped.fraction(), 0.0);
}

#[test]
fn warning_threshold_matches_displayed_ninety_percent() {
    assert!(!DriveUsage::from_blocks(106, 1000).unwrap().is_warning()); // 89.4% -> 89%
    let edge = DriveUsage::from_blocks(104, 1000).unwrap(); // 89.6% -> 90%
    assert_eq!(edge.percent(), 90);
    assert!(edge.is_warning());
    assert!(DriveUsage::from_percent(90).is_warning());
    assert!(!DriveUsage::from_percent(89).is_warning());
}

#[test]
fn huge_block_counts_never_overflow() {
    let total = u64::MAX;
    let avail = total / 4;
    let usage = DriveUsage::from_blocks(avail, total).unwrap();
    assert_eq!(usage.percent(), 75);
}
