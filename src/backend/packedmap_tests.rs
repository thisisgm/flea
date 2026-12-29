use super::*;

#[test]
fn packed_duplicates_keep_the_last_value() {
    let map = PackedMap::from_pairs([("same", "old"), ("other", "kept"), ("same", "new")]);
    assert_eq!(map.get("same"), Some("new"));
    assert_eq!(map.get("other"), Some("kept"));
    assert_eq!(map.map.entries.len(), 2);
}

#[test]
fn empty_and_single_entry_tables() {
    let empty = PackedMap::from_pairs([]);
    assert_eq!(empty.get(""), None);
    assert!(empty.map.slots.is_empty());
    assert!(empty.map.overflow.is_empty());

    let one = PackedMap::from_pairs([("", "")]);
    assert_eq!(one.get(""), Some(""));
    assert_eq!(one.get("missing"), None);
    assert!(one.arena.is_empty());
    assert_eq!(one.map.entries.len(), 1);
}

#[test]
fn submaps_share_interned_keys_and_values() {
    let mut builder = ArenaBuilder::new();
    let first = builder.table([("x", "y")]);
    let second = builder.table([("y", "x")]);
    let arena = builder.finish();
    assert_eq!(arena.len(), 2);
    assert_eq!(first.get(&arena, "x"), Some("y"));
    assert_eq!(second.get(&arena, "y"), Some("x"));
    assert_eq!(first.get(&arena, "y"), None);
    assert_eq!(second.get(&arena, "x"), None);
}

#[test]
fn colliding_keys_wrap_and_a_miss_stops_at_the_empty_slot() {
    let hash = RandomState::default();
    let cap = slot_capacity(2).unwrap();
    let mask = cap - 1;
    let keys: Vec<_> = (0..)
        .map(|n| n.to_string())
        .filter(|key| hash.hash_one(key.as_str()) as usize & mask == mask)
        .take(3)
        .collect();
    let mut builder = ArenaBuilder::new();
    let entries = [
        builder.entry(&keys[0], "first").unwrap(),
        builder.entry(&keys[1], "second").unwrap(),
    ];
    let arena = builder.finish();
    let slots = build_slots(&arena, &entries, cap, &hash);
    assert_eq!((slots[mask], slots[0], slots[1]), (0, 1, EMPTY));
    let map = SubMap {
        entries: Box::new(entries),
        slots,
        overflow: Box::new([]),
        hash,
    };
    assert_eq!(map.get(&arena, &keys[0]), Some("first"));
    assert_eq!(map.get(&arena, &keys[1]), Some("second"));
    assert_eq!(map.get(&arena, &keys[2]), None);
}

#[test]
fn packing_keeps_pairs_at_and_above_the_u16_limit() {
    let at_limit = "a".repeat(usize::from(u16::MAX));
    let above_limit = format!("{at_limit}b");
    let edge = at_limit.as_str();
    let over = above_limit.as_str();
    let map = PackedMap::from_pairs([
        (edge, edge),
        (over, "old"),
        (over, over),
        ("long wins", "old"),
        ("long wins", over),
        ("short wins", over),
        ("short wins", "new"),
    ]);
    assert_eq!(map.map.entries.len(), 2);
    assert_eq!(map.map.overflow.len(), 2);
    assert!(map.get(edge) == Some(edge));
    assert!(map.get(over) == Some(over));
    assert!(map.get("long wins") == Some(over));
    assert_eq!(map.get("short wins"), Some("new"));
    assert_eq!(map.get("missing"), None);

    let overflow_only = PackedMap::from_pairs([(over, "value")]);
    assert!(overflow_only.map.slots.is_empty());
    assert_eq!(overflow_only.get(over), Some("value"));
    assert_eq!(overflow_only.get("missing"), None);
}

#[test]
fn spans_and_slot_capacity_reject_unrepresentable_sizes() {
    let max_offset = (u32::MAX as usize).min(isize::MAX as usize);
    assert_eq!(span_offset(max_offset, 0), u32::try_from(max_offset).ok());
    assert_eq!(
        span_offset(max_offset - 1, 1),
        u32::try_from(max_offset - 1).ok()
    );
    assert_eq!(span_offset(max_offset, 1), None);
    assert_eq!(span_offset(max_offset + 1, 0), None);

    assert_eq!(slot_capacity(1), Some(8));
    assert_eq!(slot_capacity(4), Some(8));
    assert_eq!(slot_capacity(6), Some(16));
    assert_eq!(slot_capacity(u32::MAX as usize / 4 + 1), None);
    assert_eq!(slot_capacity(EMPTY as usize), None);
    assert_eq!(slot_capacity(usize::MAX), None);
}
