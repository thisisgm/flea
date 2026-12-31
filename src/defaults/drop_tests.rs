use super::*;

#[test]
fn raw_entries_preserve_cr_and_strict_claimed_rejects_malformed() {
    let lf = "[Default Applications]\ninode/directory=a.desktop\n";
    let cr = "[Default Applications]\r\ninode/directory=a.desktop\r\n";
    assert_eq!(
        raw_default_entries(lf, "inode/directory"),
        ["inode/directory=a.desktop"]
    );
    assert_eq!(
        raw_default_entries(cr, "inode/directory"),
        ["inode/directory=a.desktop\r"]
    );
    assert_eq!(
        strict_claimed_handlers(lf, "inode/directory"),
        Some(vec!["a.desktop".into()])
    );
    assert_eq!(
        strict_claimed_handlers(
            "[Default Applications]\ninode/directory=a.desktop;b.desktop;\n",
            "inode/directory"
        ),
        Some(vec!["a.desktop".into(), "b.desktop".into()])
    );
    let bad_lines = [
        "inode/directory=",
        "inode/directory=;",
        "inode/directory= a.desktop",
        "inode/directory=a.desktop; b.desktop;",
        "inode/directory=a.desktop ;b.desktop;",
        "inode/directory=a.desktop;;b.desktop;",
        "inode/directory=;a.desktop;",
        "inode/directory=a.desktop;;",
        "inode/directory=a.desktop\r",
        "inode/directory=a.desktop;\r",
        " inode/directory=a.desktop",
        "inode/directory =a.desktop",
        "inode/directory=a.desktop\ninode/directory=b.desktop",
        r"inode/directory=missing\;backup.desktop;backup.desktop;chosen.desktop;",
        r"inode/directory=a\b.desktop",
        r"inode/directory=a.desktop\",
    ];
    for line in bad_lines {
        let doc = format!("[Default Applications]\n{line}\n");
        assert_eq!(
            strict_claimed_handlers(&doc, "inode/directory"),
            None,
            "{line:?}"
        );
    }
    assert_eq!(
        strict_claimed_handlers(
            " [Default Applications]\ninode/directory=a.desktop\n",
            "inode/directory"
        ),
        None
    );
    assert_eq!(
        strict_claimed_handlers(
            "[Default Applications]\n [Added Associations]\ninode/directory=b.desktop\n[Default Applications]\ninode/directory=a.desktop\n",
            "inode/directory"
        ),
        None
    );
}

#[test]
fn indented_and_malformed_section_headers_are_detected() {
    assert!(!has_indented_section_header(
        "[Default Applications]\ninode/directory=a.desktop\n[Added Associations]\n"
    ));
    assert!(!has_indented_section_header(
        "[Default Applications]\r\ninode/directory=a.desktop\r\n"
    ));
    for doc in [
        " [Default Applications]\n",
        "\t[Added Associations]\n",
        "[Default Applications]\n [Added Associations]\ninode/directory=b.desktop\n",
        "[Default Applications]\n\r[Added Associations]\n",
    ] {
        assert!(has_indented_section_header(doc), "{doc:?}");
    }
    assert!(!has_malformed_defaults_header("[Default Applications]\n"));
    assert!(!has_malformed_defaults_header("[Default Applications]\r\n"));
    assert!(has_malformed_defaults_header("[Default Applications] \n"));
    assert!(has_malformed_defaults_header("[Default Applications]extra\n"));
}
