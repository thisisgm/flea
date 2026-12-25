use super::tests::{names, tables};
use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn a_peeked_line_echoes_hidden_last_the_way_it_echoes_hidden() {
    let d = TestDir::new("peekecho");
    d.file("a.txt", "");
    let (mime, icons) = tables();
    let off = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(
        off.contains(r#""hiddenLast":false"#),
        "the reply says which order it was asked for: {}",
        off
    );
    let on = peek_line(
        &d.path().to_string_lossy(),
        10,
        true,
        names(true),
        "",
        &mime,
        &icons,
    );
    assert!(
        on.contains(r#""hiddenLast":true"#),
        "a stale dotfiles-first column must not survive the toggle: {}",
        on
    );
    let mixed = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(true),
        "",
        &mime,
        &icons,
    );
    assert!(
        mixed.contains(r#""hidden":false"#) && mixed.contains(r#""hiddenLast":true"#),
        "the mixed pair echoes each flag in its own place: {}",
        mixed
    );
    let swapped = peek_line(
        &d.path().to_string_lossy(),
        10,
        true,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(
        swapped.contains(r#""hidden":true"#) && swapped.contains(r#""hiddenLast":false"#),
        "the reverse pair does too: {}",
        swapped
    );
    let missing = peek_line(
        &d.join("never-existed").to_string_lossy(),
        10,
        true,
        names(true),
        "",
        &mime,
        &icons,
    );
    assert!(
        missing.contains(r#""hiddenLast":true"#),
        "a refusal is still a reply to a request: {}",
        missing
    );
}

#[test]
fn a_name_needing_escapes_survives_the_hand_built_line() {
    let d = TestDir::new("peekescape");
    d.file(r#"say "hi".txt"#, "");
    let (mime, icons) = tables();
    let line = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(line.contains(r#"say \"hi\".txt"#), "got {}", line);
}

#[test]
fn a_peeked_line_echoes_first_so_a_repair_reply_cannot_land_in_a_column() {
    let d = TestDir::new("peekfirst");
    d.file("a.txt", "");
    let (mime, icons) = tables();
    let one = peek_line(
        &d.path().to_string_lossy(),
        1,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(
        one.contains(r#""first":1"#),
        "the column tells its own reply from a repair peek: {}",
        one
    );
    let wide = peek_line(
        &d.path().to_string_lossy(),
        512,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    assert!(wide.contains(r#""first":512"#), "got {}", wide);
    let missing = peek_line(
        &d.join("never-existed").to_string_lossy(),
        1,
        true,
        names(true),
        "",
        &mime,
        &icons,
    );
    assert!(
        missing.contains(r#""first":1"#),
        "a refusal is still a reply to a request: {}",
        missing
    );
}

#[test]
fn a_remembered_size_order_reaches_the_column_and_name_order_stays_the_default() {
    let d = TestDir::new("peekorder");
    // Name order is small, big, mid, so no order below can pass through the name branch by accident.
    d.file("a-small", &"x".repeat(10));
    d.file("b-big", &"x".repeat(300));
    d.file("c-mid", &"x".repeat(100));
    let (mime, icons) = tables();
    let path = d.path().to_string_lossy().to_string();
    let at = |line: &str, name: &str| {
        line.find(&format!(r#""n":"{}""#, name))
            .unwrap_or_else(|| panic!("no {} row: {}", name, line))
    };
    let by_size = peek_line(
        &path,
        10,
        false,
        Order {
            hidden_last: false,
            by: Some((crate::backend::sort::SortBy::Size, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        },
        "",
        &mime,
        &icons,
    );
    assert!(
        at(&by_size, "b-big") < at(&by_size, "c-mid")
            && at(&by_size, "c-mid") < at(&by_size, "a-small"),
        "size descending, largest first: {}",
        by_size
    );
    let reversed = peek_line(
        &path,
        10,
        false,
        Order {
            hidden_last: false,
            by: Some((crate::backend::sort::SortBy::Name, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        },
        "",
        &mime,
        &icons,
    );
    assert!(
        at(&reversed, "c-mid") < at(&reversed, "b-big")
            && at(&reversed, "b-big") < at(&reversed, "a-small"),
        "name order reversed: {}",
        reversed
    );
    let none = peek_line(&path, 10, false, names(false), "", &mime, &icons);
    assert!(
        at(&none, "a-small") < at(&none, "b-big") && at(&none, "b-big") < at(&none, "c-mid"),
        "no order asked is name order: {}",
        none
    );
}

#[test]
fn a_peeked_line_echoes_by_and_desc_only_when_the_request_carried_them() {
    use crate::backend::sort::SortBy;
    let d = TestDir::new("peekbyecho");
    d.file("a.txt", "");
    let (mime, icons) = tables();
    let path = d.path().to_string_lossy().to_string();
    let sized = peek_line(
        &path,
        10,
        false,
        Order {
            hidden_last: false,
            by: Some((SortBy::Size, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        },
        "",
        &mime,
        &icons,
    );
    assert!(
        sized.contains(r#""first":10,"by":"size","desc":true,"#),
        "the reply says which folder order sorted it: {}",
        sized
    );
    let dated = peek_line(
        &path,
        10,
        false,
        Order {
            hidden_last: false,
            by: Some((SortBy::Mtime, false)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        },
        "",
        &mime,
        &icons,
    );
    assert!(
        dated.contains(r#""by":"mtime","desc":false"#),
        "the echo is the wire spelling the request used: {}",
        dated
    );
    let plain = peek_line(&path, 10, false, names(false), "", &mime, &icons);
    assert!(
        !plain.contains(r#""by":"#) && !plain.contains(r#""desc":"#),
        "a request without an order reads the line it always did: {}",
        plain
    );
    let missing = peek_line(
        &d.join("never-existed").to_string_lossy(),
        10,
        false,
        Order {
            hidden_last: false,
            by: Some((SortBy::Name, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        },
        "",
        &mime,
        &icons,
    );
    assert!(
        missing.contains(r#""by":"name","desc":true"#),
        "a refusal is still a reply to a request: {}",
        missing
    );
}

#[test]
fn the_wire_order_maps_by_and_desc_and_refuses_a_key_it_never_defined() {
    use crate::backend::sort::SortBy;
    assert!(matches!(
        Order::wire(true, Some("size"), true),
        Ok(Order {
            hidden_last: true,
            by: Some((SortBy::Size, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        })
    ));
    assert!(matches!(
        Order::wire(false, Some("mtime"), false),
        Ok(Order {
            hidden_last: false,
            by: Some((SortBy::Mtime, false)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        })
    ));
    assert!(matches!(
        Order::wire(false, None, true),
        Ok(Order {
            hidden_last: false,
            by: None,
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        })
    ));
    assert!(matches!(
        Order::wire(false, Some("btime"), true),
        Ok(Order {
            hidden_last: false,
            by: Some((SortBy::Btime, true)),
            folder_size: crate::backend::proto::dircount::DirSizeMode::Size,
        })
    ));
    assert_eq!(
        Order::wire(false, Some("kind"), false).err(),
        Some("no such sort key; send name, size, mtime or btime")
    );
}

#[test]
fn a_peeked_line_marks_symlinks_only() {
    let d = TestDir::new("peeklink");
    d.file("regular.svg", "<svg/>");
    std::fs::create_dir(d.join("subdir")).expect("subdir");
    std::os::unix::fs::symlink(d.join("regular.svg"), d.join("alias.svg")).expect("symlink");
    let (mime, icons) = tables();
    let line = peek_line(
        &d.path().to_string_lossy(),
        10,
        false,
        names(false),
        "",
        &mime,
        &icons,
    );
    let doc = crate::jsondoc::parse(&line).expect("valid peeked json");
    let rows = doc
        .get("rows")
        .and_then(crate::jsondoc::Json::as_array)
        .expect("rows array");
    let find = |name: &str| {
        rows.iter()
            .find(|row| row.get("n").and_then(crate::jsondoc::Json::as_str) == Some(name))
            .expect("row present")
    };
    assert_eq!(
        find("alias.svg")
            .get("l")
            .and_then(crate::jsondoc::Json::as_bool),
        Some(true),
        "symlink row must carry l:true in {line}"
    );
    assert_eq!(
        find("regular.svg").get("l"),
        None,
        "regular file must omit l in {line}"
    );
    assert_eq!(
        find("subdir").get("l"),
        None,
        "directory must omit l in {line}"
    );
}
