use super::*;

#[test]
fn rev_u25_a_columns_peek_is_not_claimed_as_a_tab_peek() {
    for first in [2, 320] {
        let line = format!(
            "{{\"t\":\"peeked\",\"path\":\"/files/child\",\"first\":{first},\"n\":1,\"rows\":[{{\"n\":\"seed.txt\",\"d\":false}}],\"hidden\":false,\"hiddenLast\":false}}"
        );
        let Event::Peeked(document) = parse(&line).unwrap() else {
            panic!("every peek must keep its shared event shape");
        };
        assert_eq!(document, jsondoc::parse(&line).unwrap());
        // The same parsed event reaches the strip, which claims only its reserved folder check.
        let peek = crate::tabs::transfer::peeked(&document).unwrap();
        let mut world = crate::tabs::test_support::World::new(1);
        let mut bar = world.bar();
        let payload = crate::tabs::transfer::payload("222", "pending", "/files/child", "list", "");
        assert!(bar.strip_drop(&mut world, &payload, 0., 1));
        bar.on_peeked(
            &mut world,
            0,
            &peek.path,
            peek.hidden,
            peek.read_failed,
            peek.hidden_last,
            peek.first,
        );
        assert_eq!(
            bar.pending.is_some(),
            first != crate::tabs::transfer::PEEK_FIRST,
            "first={first}"
        );
    }
}

#[test]
fn ey65_fsinfo_figures_are_a_status_fact_with_or_without_a_class() {
    let bare = parse(r#"{"t":"fsinfo","path":"/a","fs":"btrfs","free":5}"#).unwrap();
    assert!(
        matches!(bare, Event::Filesystem(facts) if facts.name == "btrfs" && facts.free == Some(5))
    );
    let classed = parse(r#"{"t":"fsinfo","path":"/a","fs":"","free":-1,"class":"ssd"}"#).unwrap();
    assert!(
        matches!(classed, Event::FilesystemDetails { facts, class } if facts.name.is_empty() && class == "ssd")
    );
}
