use super::tests::tables;
use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn issue_533_size_ordered_peek_in_items_mode_skips_recursive_walks() {
    use crate::backend::proto::dircount::DirSizeMode;

    let d = TestDir::new("peek-folder-size-items");
    d.dir("a_small");
    d.dir("b_huge");
    d.file("a_small/tiny.bin", "a");
    d.file("b_huge/big.bin", &"x".repeat(16_384));
    d.file("small.txt", "1");
    d.file("large.txt", &"y".repeat(4096));
    let (mime, icons) = tables();
    let path = d.path().to_string_lossy().to_string();

    let items_line = peek_line(
        &path,
        10,
        false,
        Order::wire_with_mode(
            false,
            Some("size"),
            true,
            DirSizeMode::Items { hidden: false },
        )
        .unwrap(),
        "",
        &mime,
        &icons,
    );
    assert!(
        items_line.contains(r#""by":"size","desc":true,"folderSize":"items""#),
        "items mode size peek must echo folderSize: {items_line}"
    );
    let doc = crate::jsondoc::parse(&items_line).unwrap();
    let names: Vec<_> = doc
        .get("rows")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .filter_map(|row| row.get("n").and_then(|v| v.as_str()))
        .collect();
    // Without recursive walks, both folders tie at 0 bytes and reverse-tiebreak by name (b_huge, a_small)
    // whereas files still order by size descending (large.txt before small.txt).
    assert_eq!(names, ["b_huge", "a_small", "large.txt", "small.txt"]);
    // Verify ascending order reverses folder tiebreak too (proving no recursive byte walk ran).
    let asc_line = peek_line(
        &path,
        10,
        false,
        Order::wire_with_mode(
            false,
            Some("size"),
            false,
            DirSizeMode::Items { hidden: false },
        )
        .unwrap(),
        "",
        &mime,
        &icons,
    );
    let asc_doc = crate::jsondoc::parse(&asc_line).unwrap();
    let asc_names: Vec<_> = asc_doc
        .get("rows")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .filter_map(|row| row.get("n").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(asc_names, ["a_small", "b_huge", "small.txt", "large.txt"]);
    // Compare against total-size mode ascending, where recursive walk puts a_small before b_huge too,
    // and descending where recursive walk puts b_huge before a_small; add a larger file in a_small to prove divergence.
    d.file("a_small/huge.bin", &"z".repeat(65_536));
    let items_asc_after = peek_line(
        &path,
        10,
        false,
        Order::wire_with_mode(
            false,
            Some("size"),
            false,
            DirSizeMode::Items { hidden: false },
        )
        .unwrap(),
        "",
        &mime,
        &icons,
    );
    let size_asc_after = peek_line(
        &path,
        10,
        false,
        Order::wire_with_mode(false, Some("size"), false, DirSizeMode::Size).unwrap(),
        "",
        &mime,
        &icons,
    );
    let extract = |s: &str| -> Vec<String> {
        crate::jsondoc::parse(s)
            .unwrap()
            .get("rows")
            .and_then(|v| v.as_array())
            .unwrap()
            .iter()
            .filter_map(|row| row.get("n").and_then(|v| v.as_str()).map(str::to_owned))
            .collect()
    };
    assert_eq!(
        extract(&items_asc_after)[..2],
        ["a_small", "b_huge"],
        "items mode must not read child sizes below a_small"
    );
    assert_eq!(
        extract(&size_asc_after)[..2],
        ["b_huge", "a_small"],
        "total size mode still walks children"
    );
    assert_eq!(
        Order::wire_with_mode(
            false,
            Some("size"),
            true,
            DirSizeMode::Items { hidden: false }
        )
        .unwrap()
        .folder_size,
        DirSizeMode::Items { hidden: false }
    );
    assert_eq!(
        DirSizeMode::from_folder_size(r#"{"c":"peek","by":"size","folderSize":"items"}"#),
        DirSizeMode::Items { hidden: false }
    );
}
