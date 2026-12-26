use super::*;

pub(super) fn landed_two() -> Listing {
    let mut list = Listing::default();
    list.open("/d");
    let r#gen = list.generation();
    assert!(list.landed(r#gen, 2));
    assert!(list.held_rows(
        r#gen,
        0,
        vec![
            RowFacts {
                rule_hidden: false,
                listing_index: None,
                source: None,
                depth: 0,
                open: false,
                name: "Docs".into(),
                dir: true,
                size: 0,
                mtime: 0,
                birth: None,
                mode: 0o040755,
                icon: String::new(),
                link: None,
                real_modes: true,
                thumbless: false,
                kind: String::new(),
                inline: None,
                tags: None,
                emblems: [None, None],
            },
            RowFacts {
                rule_hidden: false,
                listing_index: None,
                source: None,
                depth: 0,
                open: false,
                name: "a.txt".into(),
                dir: false,
                size: 0,
                mtime: 0,
                birth: None,
                mode: 0o100644,
                icon: String::new(),
                link: None,
                real_modes: true,
                thumbless: false,
                kind: String::new(),
                inline: None,
                tags: None,
                emblems: [None, None],
            },
        ]
    ));
    list
}
