use super::*;

const ROWS: usize = 3000;

fn listing(names: impl IntoIterator<Item = String>) -> Listing {
    let mut listing = Listing::new();
    for name in names {
        listing.push(&name, false);
    }
    listing
}

fn numbered() -> Vec<String> {
    (0..ROWS).map(|n| format!("file-{n:05}")).collect()
}

fn by_set(old: &Listing, new: &Listing) -> usize {
    set_difference(&names(old), &names(new))
}

#[test]
fn the_walk_counts_exactly_what_the_set_counts() {
    let old = listing(numbered());
    let edits: [fn(&mut Vec<String>); 8] = [
        |_| {},
        |rows| rows.insert(0, "new".into()),
        |rows| drop(rows.drain(40..90)),
        |rows| rows[7] = "renamed".into(),
        // A date order moves one written file to the front.
        |rows| {
            let moved = rows.remove(2000);
            rows.insert(0, moved);
        },
        |rows| rows.truncate(1),
        |rows| rows.clear(),
        |rows| rows.reverse(),
    ];
    for (at, edit) in edits.iter().enumerate() {
        let mut rows = numbered();
        edit(&mut rows);
        let new = listing(rows);
        assert_eq!(changed_count(&old, &new), by_set(&old, &new), "edit {at}");
        assert_eq!(changed_count(&new, &old), by_set(&new, &old), "undo {at}");
    }
}

#[test]
fn one_change_in_order_reaches_no_whole_set() {
    let mut rows = numbered();
    rows.insert(1500, "new".into());
    let (old, new) = (listing(numbered()), listing(rows));
    let (removed, added) = unmatched(&old, &new).expect("both share one order");
    assert!(removed.is_empty());
    assert_eq!(added, ["new"]);
    let mut rows = numbered();
    rows.reverse();
    assert!(unmatched(&old, &listing(rows)).is_none());
}
