use super::tests::dbs;
use super::*;

#[test]
fn a_tagged_row_carries_its_names_while_an_untagged_row_carries_no_field() {
    use crate::backend::testdir::TestDir;
    let d = TestDir::new("rowstags");
    let tagged = d.file("tagged.txt", "body");
    let _plain = d.file("plain.txt", "body");
    crate::backend::tags::write_names(&tagged, &["Blue".to_string(), "Red".to_string()]).unwrap();
    let mut l = Listing::new();
    l.push("tagged.txt", false);
    l.push("plain.txt", false);
    let metas = vec![
        Meta {
            ino: None,
            birth: None,
            size: 4,
            mtime: 2,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
        Meta {
            ino: None,
            birth: None,
            size: 4,
            mtime: 2,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
    ];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        d.path(),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(s.contains(r#""tg":["Blue","Red"]"#), "{}", s);
    assert_eq!(
        s.matches(r#""tg""#).count(),
        1,
        "only the tagged row carries the field: {}",
        s
    );
}

#[test]
fn a_network_base_reads_no_attributes_even_where_a_file_carries_some() {
    use crate::backend::testdir::TestDir;
    let d = TestDir::new("rowstagsremote");
    let tagged = d.file("tagged.txt", "body");
    crate::backend::tags::write_names(&tagged, &["Red".to_string()]).unwrap();
    // An absolute name reaches the tagged file whatever the base claims, so only the class gate can refuse it.
    let absolute = tagged.to_string_lossy().into_owned();
    let mut l = Listing::new();
    l.push(&absolute, false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 4,
        mtime: 2,
        mode: 33188,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/run/user/1000/gvfs/smb-share:server=nas,share=media"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(!s.contains(r#""tg""#), "{}", s);
}

#[test]
fn dot_hidden_rules_mark_rows_and_peeks_when_shown() {
    use flea::bytename::ExactText as _;

    let root = super::super::testdir::TestDir::new("hidden-name-rows");
    root.file(".hidden", "quiet.txt\n");
    root.file("quiet.txt", "");
    root.file("visible.txt", "");
    let path = root.path().exact_text();
    let (listing, _) = super::super::scan::scan(&path, true).unwrap();
    let (metas, ms) = super::super::meta::stat_range(root.path(), &listing, 0, listing.len());
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let line = rows_line(
        root.path(),
        &listing,
        &metas,
        Window { start: 0, ms },
        Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    let peek = super::super::peek::peek_line(
        &path,
        8,
        true,
        super::super::peek::Order::wire(false, None, false).unwrap(),
        "",
        &mime,
        &icons,
    );
    for reply in [line, peek] {
        assert_rule_hidden_rows(&reply, Some(true));
    }
}

fn assert_rule_hidden_rows(reply: &str, quiet: Option<bool>) {
    let document = flea::jsondoc::parse(reply).unwrap();
    let rows = document.get("rows").unwrap().as_array().unwrap();
    let flag = |name| {
        rows.iter()
            .find(|row| row.get("n").and_then(flea::jsondoc::Json::as_str) == Some(name))
            .unwrap()
            .get("h")
            .and_then(flea::jsondoc::Json::as_bool)
    };
    assert_eq!(flag("quiet.txt"), quiet, "{reply}");
    assert_eq!(flag("visible.txt"), None, "{reply}");
}

#[test]
fn rows_cache_splices_the_hidden_flag_from_the_current_span() {
    use super::super::{mountinfo, searchrowcache, testdir::TestDir};

    let root = TestDir::new("hidden-name-cache");
    root.file("quiet.txt", "");
    root.file("visible.txt", "");
    let mut listing = Listing::new();
    listing.push("quiet.txt", false);
    listing.push("visible.txt", false);
    let mut hidden = Listing::new();
    hidden.push("quiet.txt", false);
    hidden.push("visible.txt", false);
    hidden.spans[0].mark_hidden();

    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let body = mountinfo::read_body();
    let mut cache = searchrowcache::Cache::default();
    for (listing, expected) in [
        (&hidden, Some(true)),
        (&listing, None),
        (&hidden, Some(true)),
    ] {
        let (metas, ms) = cache.window(root.path(), listing, 0, 2, &body);
        let reply = rows_line_cached(
            root.path(),
            &body,
            listing,
            &metas,
            Window { start: 0, ms },
            Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &thumbs,
                kinds: &mut kinds,
            },
            &mut cache,
        );
        assert_rule_hidden_rows(&reply, expected);
        assert_eq!(
            cache.renders, 2,
            "only the first response renders base rows"
        );
    }
}
