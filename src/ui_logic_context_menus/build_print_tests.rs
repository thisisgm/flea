use super::build::listing_entries;
use super::build_tests::st;
use super::testkit::*;

#[test]
fn print_convert_and_combine() {
    let i18n = english();
    let print = listing_entries(&st(|p| p.printable = true));
    check(
        "Print joins the first group after Open With",
        actions(&print).starts_with("open,openWith,print,"),
        true,
    );
    check(
        "Print ends in an ellipsis and wears the printer mark",
        format!(
            "{}|{}",
            label(&i18n, entry(&print, "print")),
            entry(&print, "print").unwrap().glyph.unwrap()
        ),
        "Print\u{2026}|printer".into(),
    );
    check(
        "It shows only for kinds that print faithfully",
        entry(&listing_entries(&state()), "print").is_none(),
        true,
    );
    let three = listing_entries(&st(|p| {
        p.printable = true;
        p.selection_count = 3;
        p.selection_images = 3
    }));
    check(
        "Print 3 Items and Rename 3 Items name the selection",
        format!(
            "{}|{}",
            label(&i18n, entry(&three, "print")),
            label(&i18n, entry(&three, "rename"))
        ),
        "Print 3 Items\u{2026}|Rename 3 Items\u{2026}".into(),
    );
    check(
        "Combine Images sits under Convert in the group Compress leads",
        actions(&three).contains("compress,convert,combineImages"),
        true,
    );
    check(
        "Convert stays for three images",
        label(&i18n, entry(&three, "convert")),
        "Convert\u{2026}".into(),
    );
    check(
        "Combine Images shows only while two or more images are selected",
        entry(&listing_entries(&state()), "combineImages").is_none(),
        true,
    );
    let mixed = listing_entries(&st(|p| {
        p.selection_count = 3;
        p.selection_images = 2
    }));
    check(
        "a mixed selection offers neither Convert nor Combine Images",
        (
            entry(&mixed, "convert").is_none(),
            entry(&mixed, "combineImages").is_none(),
        ),
        (true, true),
    );
}
