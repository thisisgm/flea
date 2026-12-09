use super::*;
use flea::jsondoc::{parse, Json};

fn fixture() -> Fixture {
    let f = Fixture::new();
    std::fs::create_dir(f.root.join("sub")).unwrap();
    std::fs::create_dir(f.root.join("covered")).unwrap();
    for name in [
        "quiet.txt",
        "still.txt",
        "normal.txt",
        "sub/quiet.txt",
        "covered/a.txt",
    ] {
        std::fs::write(f.root.join(name), "needle\n").unwrap();
    }
    std::fs::write(f.root.join(".hidden"), "quiet.txt\nstill.txt\ncovered\n").unwrap();
    f
}

fn assert_hidden_rows(reply: &str) {
    let rows: Vec<_> = reply
        .lines()
        .filter_map(|line| {
            let doc = parse(line).unwrap();
            doc.get("rows")?.as_array().map(<[_]>::to_vec)
        })
        .flatten()
        .collect();
    for (name, expected) in [
        ("quiet.txt", Some(true)),
        ("still.txt", Some(true)),
        ("normal.txt", None),
        ("sub/quiet.txt", None),
        ("covered/a.txt", None),
    ] {
        let row = rows
            .iter()
            .find(|row| row.get("n").and_then(Json::as_str) == Some(name))
            .unwrap_or_else(|| panic!("missing {name} in {reply}"));
        assert_eq!(row.get("h").and_then(Json::as_bool), expected, "{name}");
    }
}

#[test]
fn filename_search_carries_hidden_names_in_head_and_later_rows() {
    let mut f = fixture();
    let root = escape(&f.root.to_string_lossy());
    f.request(&format!(
        r#"{{"c":"searchopen","path":"{root}","folder":"{root}","hidden":true}}"#
    ));
    crate::backend::searchwalkhold::wait_walk_landed(
        &f.rx,
        f.st.search_session.as_ref().unwrap(),
        Duration::from_secs(10),
        |_| false,
    );
    f.request(r#"{"c":"searchquery","query":"quiet.txt","gen":1,"count":1}"#);
    f.finish();
    let head_rows: Vec<_> = f
        .text()
        .lines()
        .filter_map(|line| {
            let doc = parse(line).unwrap();
            doc.get("rows")?.as_array().map(<[_]>::to_vec)
        })
        .flatten()
        .collect();
    assert_eq!(head_rows.len(), 1);
    assert_eq!(
        head_rows[0].get("n").and_then(Json::as_str),
        Some("quiet.txt")
    );
    assert_eq!(head_rows[0].get("h").and_then(Json::as_bool), Some(true));

    f.out.clear();
    f.request(r#"{"c":"searchquery","query":"txt","gen":2,"count":1}"#);
    f.finish();
    f.request(r#"{"c":"window","start":1,"count":4,"gen":2}"#);
    assert_hidden_rows(&f.text());
}

#[test]
fn contents_search_carries_hidden_names_in_rows() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = fixture();
    f.search(true, 1, 10);
    f.finish();
    assert_hidden_rows(&f.text());

    f.out.clear();
    f.search(false, 2, 10);
    f.finish();
    assert_eq!(f.st.listing.len(), 2);
    assert_eq!(f.st.listing.name(0), "normal.txt");
    assert_eq!(f.st.listing.name(1), "sub/quiet.txt");
}
