use super::*;
use crate::list::pane::Held;
use gpui::GlyphRun;
use gpui::{font, px};

fn shaping(listing: usize) -> Shaping {
    Shaping {
        listing,
        font: font("JetBrains Mono"),
        body: px(14.),
        caption: px(12.),
        name_cells: 40,
        scale: 1.,
        ..Shaping::default()
    }
}

fn prepared() -> Prepared {
    Prepared::default()
}

fn facts(name: &str) -> RowFacts {
    RowFacts {
        name: name.into(),
        size: 26,
        mtime: 1_760_600_000,
        mode: 0o100644,
        icon: "text-plain".into(),
        real_modes: true,
        ..RowFacts::default()
    }
}

#[test]
fn the_cache_stays_bounded_reuses_rows_and_drops_them_on_a_new_shaping() {
    let mut cache = RowCache::default();
    let row = facts("a.txt");
    cache.begin(&shaping(1), 87);
    for index in 0..10_000 {
        cache.get_or_prepare(index, &row, prepared);
        assert!(cache.len() <= 87);
    }
    assert_eq!((cache.misses, cache.hits, cache.peak), (10_000, 0, 87));
    let kept = cache.get_or_prepare(9_999, &row, || panic!("a cached row was shaped again"));
    assert!(Rc::ptr_eq(
        &kept,
        &cache.get_or_prepare(9_999, &row, prepared)
    ));
    assert_eq!(cache.hits, 2);
    cache.begin(&shaping(1), 30);
    assert_eq!(cache.len(), 30);
    cache.get_or_prepare(9_999, &row, || {
        panic!("the newest row was evicted before older ones")
    });
    cache.begin(&shaping(2), 30);
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.order_len(), 0);
}

#[test]
fn a_row_whose_facts_changed_in_the_same_listing_is_shaped_again_and_an_equal_copy_is_not() {
    let mut cache = RowCache::default();
    cache.begin(&shaping(1), 87);
    let first = cache.get_or_prepare(0, &facts("a.txt"), prepared);
    let fresh_copy = facts("a.txt");
    let reused = cache.get_or_prepare(0, &fresh_copy, || panic!("equal facts were shaped again"));
    assert!(Rc::ptr_eq(&first, &reused));
    let changes: [fn(&mut RowFacts); 7] = [
        |row| row.size = 12_345_678,
        |row| row.mtime += 60,
        |row| row.mode = 0o100755,
        |row| row.icon = "image-x-generic".into(),
        |row| row.link = Some("target".into()),
        |row| row.real_modes = false,
        |row| row.dir = true,
    ];
    let mut last = reused;
    for (step, change) in changes.iter().enumerate() {
        let mut row = facts("a.txt");
        change(&mut row);
        let shaped = cache.get_or_prepare(0, &row, prepared);
        assert!(
            !Rc::ptr_eq(&last, &shaped),
            "change {step} reused the row shaped from older facts"
        );
        assert!(Rc::ptr_eq(
            &shaped,
            &cache.get_or_prepare(0, &row, || panic!("change {step} shaped twice"))
        ));
        last = cache.get_or_prepare(0, &facts("a.txt"), prepared);
    }
    assert_eq!(cache.len(), 1, "a reshaped row took a second entry");
    assert_eq!(
        (cache.misses, cache.hits),
        (1 + 2 * changes.len() as u64, 1 + changes.len() as u64)
    );
}

#[test]
fn a_walked_size_or_a_clip_mark_reshapes_its_row_and_nothing_else() {
    let mut cache = RowCache::default();
    cache.begin(&shaping(1), 87);
    let folder = RowFacts {
        dir: true,
        ..facts("Docs")
    };
    let first = cache.get_or_prepare_with(0, &folder, Extra::default(), prepared);
    let walked = Extra {
        walked: Some(Size {
            bytes: 4_096,
            partial: true,
        }),
        clipped: false,
        drop: None,
    };
    let sized = cache.get_or_prepare_with(0, &folder, walked, prepared);
    assert!(
        !Rc::ptr_eq(&first, &sized),
        "a folder kept its dot after its walk answered"
    );
    let clipped = Extra {
        clipped: true,
        ..walked
    };
    let narrowed = cache.get_or_prepare_with(0, &folder, clipped, prepared);
    assert!(
        !Rc::ptr_eq(&sized, &narrowed),
        "a clip mark did not narrow the name"
    );
    let again = cache.get_or_prepare_with(0, &folder, clipped, || {
        panic!("an equal row was shaped again")
    });
    assert!(Rc::ptr_eq(&narrowed, &again));
    assert_eq!(cache.len(), 1);
}

#[test]
fn hit_promotion_evicts_least_recently_used_in_exact_order() {
    let mut cache = RowCache::default();
    cache.begin(&shaping(1), 3);
    let r0 = facts("r0");
    let r1 = facts("r1");
    let r2 = facts("r2");
    let r3 = facts("r3");
    let r4 = facts("r4");

    let p0 = cache.get_or_prepare(0, &r0, prepared);
    let _p1 = cache.get_or_prepare(1, &r1, prepared);
    let p2 = cache.get_or_prepare(2, &r2, prepared);

    // Promote row 0 via hit; row 1 is now the LRU entry.
    let hit0 = cache.get_or_prepare(0, &r0, || panic!("row 0 should be cached"));
    assert!(Rc::ptr_eq(&p0, &hit0));

    // Inserting row 3 must evict row 1, keeping rows 0 and 2.
    let _p3 = cache.get_or_prepare(3, &r3, prepared);
    assert_eq!(cache.len(), 3);
    assert!(cache.facts(1).is_none(), "row 1 should have been evicted");
    assert!(Rc::ptr_eq(
        &p2,
        &cache.get_or_prepare(2, &r2, || panic!("row 2 should stay cached"))
    ));

    // Promote row 0 via get_or_prepare_marked; row 3 is now oldest among {0, 2, 3}.
    let rev = (1, 1, 1);
    let (marked0, _, _) = cache.get_or_prepare_marked(
        0,
        &r0,
        rev,
        None,
        || (Extra::default(), None),
        |_, _| prepared(),
    );
    assert!(Rc::ptr_eq(&p0, &marked0));
    let (marked0_hit, _, _) = cache.get_or_prepare_marked(
        0,
        &r0,
        rev,
        None,
        || panic!("marked hit should not re-resolve"),
        |_, _| panic!("marked hit should not reshape"),
    );
    assert!(Rc::ptr_eq(&p0, &marked0_hit));

    // Inserting row 4 must evict row 3 (since 2 and 0 were touched more recently).
    let _p4 = cache.get_or_prepare(4, &r4, prepared);
    assert_eq!(cache.len(), 3);
    assert!(cache.facts(3).is_none(), "row 3 should have been evicted");
    assert!(cache.facts(0).is_some());
    assert!(cache.facts(2).is_some());
    assert!(cache.facts(4).is_some());
    assert_eq!(cache.fallback_scans, 0);
}

#[test]
fn reindex_preserves_lru_eviction_order() {
    let mut cache = RowCache::default();
    cache.begin(&shaping(1), 3);
    cache.get_or_prepare(0, &facts("a"), prepared);
    cache.get_or_prepare(1, &facts("b"), prepared);
    cache.get_or_prepare(2, &facts("c"), prepared);
    // Touch "a" so recency order is b < c < a.
    cache.get_or_prepare(0, &facts("a"), || panic!("a should hit"));

    // Renumber to 10="c", 11="b", 12="a".
    let held = Held {
        listing: 2,
        total: 3,
        start: 10,
        rows: vec![facts("c"), facts("b"), facts("a")],
    };
    cache.reindex(&held);
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.order_len(), cache.len());

    // Shrink capacity to 2: "b" (index 11) must be evicted first.
    cache.begin(&shaping(2), 2);
    assert_eq!(cache.len(), 2);
    assert!(cache.facts(11).is_none(), "oldest row b must evict first");
    assert!(cache.facts(10).is_some());
    assert!(cache.facts(12).is_some());
    assert_eq!(cache.fallback_scans, 0);
}

#[test]
fn repeated_hits_compact_order_queue_with_zero_stale_leaks() {
    let mut cache = RowCache::default();
    cache.begin(&shaping(1), 16);
    let row = facts("steady.txt");
    cache.get_or_prepare(0, &row, prepared);
    for _ in 0..50_000 {
        cache.get_or_prepare(0, &row, || panic!("steady row must always hit"));
        assert!(
            cache.order_len() <= super::order_limit(16),
            "order queue grew past bound: {}",
            cache.order_len()
        );
    }
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.hits, 50_000);
    assert_eq!(cache.fallback_scans, 0);
}

#[test]
fn perf_list_grid_caption_cache_reuses_rows_caps_entries_and_resets_shaping() {
    let mut cache = RowCache::default();
    let mut style = shaping(1);
    cache.begin(&style, 2);
    let first = cache.get_or_prepare_marked(
        0,
        &facts("first"),
        (1, 1, 1),
        None,
        || (Extra::default(), None),
        |_, captions| {
            captions.shape("same caption", || Arc::new(LineLayout::default()));
            prepared()
        },
    );
    let original = Arc::clone(&cache.captions.0["same caption"]);
    cache.begin(&style, 2);
    let second = cache.get_or_prepare_marked(
        1,
        &facts("second"),
        (1, 1, 1),
        None,
        || (Extra::default(), None),
        |_, captions| {
            let reused = captions.shape("same caption", || panic!("caption was shaped twice"));
            assert!(Arc::ptr_eq(&original, &reused));
            prepared()
        },
    );
    assert!(!Rc::ptr_eq(&first.0, &second.0));

    for number in 0..CAPTION_CAP {
        cache
            .captions
            .shape(&number.to_string(), || Arc::new(LineLayout::default()));
        assert!(cache.captions.0.len() <= CAPTION_CAP);
    }
    assert_eq!(cache.captions.0.len(), 1);
    style.caption = px(13.);
    cache.begin(&style, 2);
    assert!(cache.captions.0.is_empty());
    assert!(cache.is_empty());
}

#[test]
fn row_width_change_keeps_captions_and_fitting_names() {
    let mut cache = RowCache::default();
    let mut shaping = Shaping {
        listing: 1,
        name_cells: 12,
        clip_cells: 10,
        advance: 1.,
        ..Shaping::default()
    };
    cache.begin(&shaping, 8);
    let facts = RowFacts::default();
    let make = |width, width_sensitive| Prepared {
        name: GlyphRun::new(Arc::new(LineLayout {
            width: gpui::px(width),
            ..LineLayout::default()
        })),
        width_sensitive,
        ..Prepared::default()
    };
    let short = cache.get_or_prepare(0, &facts, || make(4., false));
    let long = cache.get_or_prepare(1, &facts, || make(11., false));
    let elided = cache.get_or_prepare(2, &facts, || make(5., true));
    let caption = cache
        .captions
        .shape("caption", || Arc::new(LineLayout::default()));

    shaping.name_cells = 8;
    shaping.clip_cells = 6;
    cache.begin(&shaping, 8);

    assert!(Arc::ptr_eq(
        &caption,
        &cache
            .captions
            .shape("caption", || panic!("caption was discarded"))
    ));
    assert!(Rc::ptr_eq(
        &short,
        &cache.get_or_prepare(0, &facts, || panic!("fitting name was discarded"))
    ));
    assert!(!Rc::ptr_eq(
        &long,
        &cache.get_or_prepare(1, &facts, || make(7., true))
    ));
    assert!(!Rc::ptr_eq(
        &elided,
        &cache.get_or_prepare(2, &facts, || make(6., true))
    ));
}

#[test]
fn row_width_reuse_accounts_for_clip_indent_and_missing_glyph_advance() {
    let shaping = Shaping {
        name_cells: 16,
        clip_cells: 8,
        ..Shaping::default()
    };
    let mut entry = Entry {
        facts: RowFacts::default(),
        extra: Extra {
            clipped: true,
            ..Extra::default()
        },
        prepared: Rc::new(Prepared {
            label: "abcde".into(),
            name_inset: 4,
            ..Prepared::default()
        }),
        used: 0,
        revision: (1, 1, 1),
        window: 0,
        clip: None,
    };
    assert!(!entry.fits(&shaping));
    entry.extra.clipped = false;
    assert!(entry.fits(&shaping));
}
