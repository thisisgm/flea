use super::*;

// One index of `count` rows per stem, each stem followed by a four-digit number and `.txt`; returns the DP and pending counts and the reference order.
fn bound_case(dir: &str, groups: &[(&str, usize)], needle: &str) -> (usize, usize, Vec<String>) {
    let dir = TestDir::new(dir);
    let scope = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    let mut index = Index::new();
    for &(stem, count) in groups {
        for i in 0..count {
            index.push(format!("{stem}{i:04}.txt"), false);
        }
    }
    *session.index.lock().unwrap() = index;
    let order = reference(&session, needle)
        .order
        .into_iter()
        .map(|(path, _, _)| path)
        .collect();
    let (mut r#gen, mut seen) = (0, Seen::default());
    let (dp, pending) = check(&mut session, &mut r#gen, needle, CHUNK, &mut seen);
    (dp, pending, order)
}

#[test]
fn search_head_leaves_unscored_the_path_only_rows_whose_bound_cannot_reach_the_window() {
    // Each name spells r, e, d at word starts, so it scores above any row whose name holds none of them under `shared`.
    let (strong, weak) = (CHUNK + 50, 3 * CHUNK);
    let (dp, pending, _) = bound_case(
        "searchpathbound",
        &[("a/r_e_d_", strong), ("shared/x_", weak)],
        "red",
    );
    assert_eq!(pending, strong + weak, "every match sits in the NAME class");
    assert_eq!(
        dp, strong,
        "the head scored the strong names and no row under `shared`"
    );
}

#[test]
fn search_head_scores_a_path_only_row_whose_basename_suffix_reaches_the_window_floor() {
    // r/ed_ and _rx_e_d_ both score NAME + 27 and the shorter path wins the tie, so the floor is 27 and every r/ row ranks first.
    let (names, paths) = (CHUNK + 50, 20);
    let (dp, pending, order) = bound_case(
        "searchpathadmit",
        &[("a/_rx_e_d_", names), ("r/ed_", paths)],
        "red",
    );
    assert_eq!(
        order[..CHUNK]
            .iter()
            .filter(|path| path.starts_with("r/"))
            .count(),
        paths,
        "every r/ row belongs in the window"
    );
    assert_eq!(dp, pending, "the bound admitted every r/ row to its DP");
}

#[test]
fn search_head_scores_a_path_only_row_whose_parent_ends_in_the_needle_prefix() {
    // re/d_ takes r and e in the parent and scores NAME + 23, its bound exactly, tied with every _rxxx_exx_d_ name at the floor.
    let (names, paths) = (CHUNK + 50, 20);
    let (dp, pending, order) = bound_case(
        "searchpathcross",
        &[("a/_rxxx_exx_d_", names), ("re/d_", paths)],
        "red",
    );
    assert_eq!(
        order[..CHUNK]
            .iter()
            .filter(|path| path.starts_with("re/"))
            .count(),
        paths,
        "every re/ row belongs in the window"
    );
    assert_eq!(
        dp, pending,
        "a bound equal to the floor admitted every re/ row to its DP"
    );
}

#[test]
fn search_head_moves_below_every_row_scored_under_the_window_floor() {
    // r_e_d_ names score NAME + 44 and fill the window, and every _rxxxx_exx_d_ name scores 22, so none of those can reach it.
    let (strong, weak) = (CHUNK + 50, 3 * CHUNK);
    let dir = TestDir::new("searchheadfloor");
    let scope = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    let mut index = Index::new();
    for (stem, count) in [("a/r_e_d_", strong), ("a/_rxxxx_exx_d_", weak)] {
        for i in 0..count {
            index.push(format!("{stem}{i:04}.txt"), false);
        }
    }
    *session.index.lock().unwrap() = index;
    assert!(
        reference(&session, "red").order[..strong]
            .iter()
            .all(|(path, _, _)| path.starts_with("a/r_e_d_")),
        "every r_e_d_ row ranks above every _rxxxx_exx_d_ row"
    );
    session.query(1, "red", CHUNK).unwrap();
    assert_eq!(
        session
            .pending_rest
            .as_ref()
            .map_or(0, |rest| rest.ranked.len()),
        strong - CHUNK,
        "only the r_e_d_ rows past the window wait ranked"
    );
    let (mut r#gen, mut seen) = (1, Seen::default());
    check(&mut session, &mut r#gen, "red", CHUNK, &mut seen);
}

#[test]
fn search_head_floor_counts_the_rows_of_earlier_classes() {
    // red_ PREFIX rows take all but 100 places, so the floor is the 100th name at NAME + 44 and the re/ rows bounded at 23 skip their DP.
    let (prefix, names, paths) = (CHUNK - 100, 100, 20);
    let groups = [
        ("a/red_", prefix),
        ("a/r_e_d_", names),
        ("re/d_", paths),
        ("re/d_e_", paths),
    ];
    let (dp, pending, order) = bound_case("searchheadclasses", &groups, "red");
    assert!(
        order[..prefix]
            .iter()
            .all(|path| path.starts_with("a/red_"))
            && order[prefix..CHUNK]
                .iter()
                .all(|path| path.starts_with("a/r_e_d_")),
        "the PREFIX rows and then the names fill the window"
    );
    assert_eq!(
        pending,
        names + 2 * paths,
        "the names and the re/ rows sit in the NAME class"
    );
    assert_eq!(dp, names, "the head scored every name and no re/ row");
}

#[test]
fn search_head_moves_below_every_resolved_row_a_pruned_path_row_could_tie() {
    // Names at NAME + 27 set the floor; re/d_ and re/d_e_ score 23 under it, and a chunk of _rxxxx_exx_d_ names at 22 could fill the first rest chunk alone.
    let (strong, paths, low) = (CHUNK + 50, 20, CHUNK);
    let groups = [
        ("a/_rx_e_d_", strong),
        ("re/d_", paths),
        ("re/d_e_", paths),
        ("a/_rxxxx_exx_d_", low),
    ];
    let (dp, pending, order) = bound_case("searchpathceiling", &groups, "red");
    let first = |stem: &str| {
        order
            .iter()
            .position(|path| path.starts_with(stem))
            .unwrap()
    };
    let last_path = order
        .iter()
        .rposition(|path| path.starts_with("re/"))
        .unwrap();
    assert!(
        first("re/") >= CHUNK && last_path < first("a/_rxxxx_"),
        "every re/ row ranks after the window and above every 22-point name"
    );
    assert_eq!(
        pending,
        strong + 2 * paths + low,
        "every match sits in the NAME class"
    );
    assert_eq!(
        dp,
        strong + low,
        "the head scored every name and no re/ row"
    );
}

#[test]
fn search_typo_rows_answer_only_a_query_no_basename_holds() {
    // FP-1: one-edit words never sit beside a real hit, and a query with no real hit still finds its word by typo.
    let dir = TestDir::new("searchtypohide");
    let scope = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    let mut index = Index::new();
    for path in [
        "notes/flea.txt",
        "Flea-notes.md",
        "audio-flac.flac",
        "fleet.txt",
        "flex.rs",
        "flame.png",
        "src/render_frame.rs",
    ] {
        assert!(index.push(path, false));
    }
    *session.index.lock().unwrap() = index;
    let (mut r#gen, mut seen) = (0, Seen::default());
    for (query, want) in [
        ("flea", &["Flea-notes.md", "notes/flea.txt"][..]),
        ("frame", &["src/render_frame.rs"]),
        ("flae", &["notes/flea.txt", "fleet.txt"]),
    ] {
        check(&mut session, &mut r#gen, query, CHUNK, &mut seen);
        let files: Vec<_> = reference(&session, query)
            .order
            .into_iter()
            .filter(|(_, dir, _)| !dir)
            .map(|(path, _, _)| path)
            .collect();
        let typo = files
            .iter()
            .filter(|path| !want.iter().any(|name| path.ends_with(name)))
            .count();
        assert!(
            want.iter()
                .all(|name| files.iter().any(|path| path.ends_with(name))),
            "{query:?} lists {want:?}: {files:?}"
        );
        assert!(
            query == "flae" || typo == 0,
            "{query:?} lists no typo row beside its real hits: {files:?}"
        );
    }
    // A mid-word dropped letter leaves "flea" a shadow of "flac": never listed, still kept for narrowing.
    let mut index = Index::new();
    for path in ["audio-flac.flac", "music/song.flac"] {
        assert!(index.push(path, false));
    }
    *session.index.lock().unwrap() = index;
    check(&mut session, &mut r#gen, "flea", CHUNK, &mut seen);
    let answer = session.query(r#gen + 1, "flea", CHUNK).unwrap();
    assert_eq!(
        (answer.total, session.last_matches.len()),
        (0, 2),
        "shadow rows are kept for narrowing and never listed"
    );
}
