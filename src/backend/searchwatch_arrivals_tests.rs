use super::*;
use crate::backend::testdir::TestDir;

fn arrival_under_replaced_parent_skips_statx(fstype: &str) {
    let dir = TestDir::new("arrival-remote-parent");
    let local = dir.dir("noise");
    let remote = dir.dir("remote");
    dir.isolated_file("noise/other", "local");
    dir.isolated_file("remote/other", "remote");
    let rel = Path::new("noise/other");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/root rw\n2 1 0:41 / {} rw - {fstype} none rw\n",
        remote.display(),
    );
    let _mounts = iomount::test_hold_body(body);
    let mut arrival = FileArrivals::default();
    arrival.record(rel);
    std::fs::rename(&local, dir.join("parked")).unwrap();
    std::os::unix::fs::symlink(remote, local).unwrap();

    let calls = statx::calls::watch(dir.path());
    let resolved = arrival.resolve_links(dir.path());
    assert!(calls.for_name("noise/other").is_empty());
    assert!(resolved.is_none());
    assert!(arrival.may_link());
}

#[test]
fn arrival_under_replaced_parent_skips_autofs_statx() {
    arrival_under_replaced_parent_skips_statx("autofs");
}

#[test]
fn arrival_under_replaced_parent_skips_remote_statx() {
    arrival_under_replaced_parent_skips_statx("fuse.sshfs");
    let dir = TestDir::new("arrival-mount-table-failure");
    dir.isolated_file("other", "local");
    let calls = statx::calls::watch(dir.path());
    let mut no_mount_table = FileArrivals::default();
    no_mount_table.record(Path::new("other"));
    iomount::with_mountinfo_failure(|| assert!(no_mount_table.resolve_links(dir.path()).is_none()));
    assert!(no_mount_table.may_link());
    assert!(calls.for_name("other").is_empty());
}

#[test]
fn move_arrival_tracks_destination_and_fails_closed_on_conflicts() {
    let dir = TestDir::new("move-arrival-links");
    dir.dir("work");
    let needle = dir.isolated_file("needle.txt", "x");
    dir.isolated_file("work/b.tmp", "3");

    // Clean atomic save: a.tmp -> b.tmp resolves link count 1 at b.tmp.
    let mut clean = FileArrivals::default();
    clean.record(Path::new("work/a.tmp"));
    clean.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/b.tmp"));
    assert!(clean.seen() && !clean.may_link());
    assert_eq!(clean.resolve_links(dir.path()), Some(Vec::new()));
    assert!(!clean.may_link());

    // Pending move_arrival still breaks continuity for an earlier burst tracking either source or destination.
    for earlier_path in ["work/a.tmp", "work/b.tmp"] {
        let mut earlier = FileArrivals::default();
        earlier.record(Path::new(earlier_path));
        earlier.check_departures(&clean, false, &[]);
        assert!(
            earlier.may_link(),
            "earlier burst tracking {earlier_path} must fail closed"
        );
    }

    // Hard-linked arrival moved to b.tmp is caught by resolve_links (nlink == 2).
    std::fs::remove_file(dir.join("work/b.tmp")).unwrap();
    std::fs::hard_link(&needle, dir.join("work/b.tmp")).unwrap();
    let mut linked = FileArrivals::default();
    linked.record(Path::new("work/a.tmp"));
    linked.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/b.tmp"));
    assert!(linked.resolve_links(dir.path()).is_none());
    assert!(linked.may_link());

    // Overwriting an existing arrival from the same burst fails closed.
    let mut overwrite = FileArrivals::default();
    overwrite.record(Path::new("work/b.tmp"));
    overwrite.record(Path::new("work/a.tmp"));
    overwrite.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/b.tmp"));
    assert!(overwrite.may_link());

    // Departing destination or recreating source after move fails closed.
    let mut departed_dst = FileArrivals::default();
    departed_dst.record(Path::new("work/a.tmp"));
    departed_dst.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/b.tmp"));
    departed_dst.depart(PathBuf::from("work/b.tmp"));
    assert!(departed_dst.may_link());

    let mut reused_src = FileArrivals::default();
    reused_src.record(Path::new("work/a.tmp"));
    reused_src.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/b.tmp"));
    reused_src.record(Path::new("work/a.tmp"));
    assert!(reused_src.may_link());

    // Self-move fails closed.
    let mut same = FileArrivals::default();
    same.record(Path::new("work/a.tmp"));
    same.move_arrival(Path::new("work/a.tmp"), PathBuf::from("work/a.tmp"));
    assert!(same.may_link());
}

#[test]
fn split_burst_existing_move_relocates_missing_arrival_and_rejects_overwrite() {
    let dir = TestDir::new("split-burst-move");
    dir.dir("work");
    let needle = dir.isolated_file("needle.txt", "x");
    dir.isolated_file("work/b.tmp", "3");

    let mut first = FileArrivals::default();
    first.record(Path::new("work/a.tmp"));
    let missing = first
        .resolve_links(dir.path())
        .expect("missing path waits for pending move");
    assert_eq!(missing, vec![PathBuf::from("work/a.tmp")]);

    let mut pending = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    pending.depart_event(&mut moves, PathBuf::from("work/a.tmp"), MOVED_FROM, 77);
    pending.arrive_event(&mut moves, Path::new("work/b.tmp"), MOVED_TO, 77);
    pending.flush_moves(moves);

    let relocated = first.check_departures(&pending, false, &missing);
    assert_eq!(relocated, vec![PathBuf::from("work/b.tmp")]);
    assert!(FileArrivals::verify_single_links(dir.path(), &relocated));
    first.confirm_relocated(&pending, false, &relocated);
    assert!(!first.may_link());

    // Hard link at b.tmp fails verify_single_links.
    std::fs::remove_file(dir.join("work/b.tmp")).unwrap();
    std::fs::hard_link(&needle, dir.join("work/b.tmp")).unwrap();
    assert!(!FileArrivals::verify_single_links(dir.path(), &relocated));

    // If first burst also tracked b.tmp, moving a.tmp -> b.tmp must fail closed.
    let mut both = FileArrivals::default();
    both.record(Path::new("work/a.tmp"));
    both.record(Path::new("work/b.tmp"));
    let _ = both.check_departures(&pending, false, &[]);
    assert!(both.may_link());
}

#[test]
fn bulk_existing_renames_avoid_quadratic_moved_scan_and_evict_descendants() {
    // 4,096 distinct a0000 -> b0000 .. a4095 -> b4095 renames in one watched directory.
    let _ = work_counts::take();
    let mut asc = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    for i in 0..TOUCHED_CAP {
        let cookie = (i + 1) as u32;
        let from = PathBuf::from(format!("work/a{i:04}"));
        let to = PathBuf::from(format!("work/b{i:04}"));
        asc.depart_event(&mut moves, from, MOVED_FROM, cookie);
        asc.arrive_event(&mut moves, &to, MOVED_TO, cookie);
    }
    asc.flush_moves(moves);
    let (asc_checks, _) = work_counts::take();
    assert!(!asc.may_link());
    assert_eq!(asc.moved.len(), TOUCHED_CAP);
    assert!(
        asc_checks < 100_000,
        "ascending 4096-rename prefix checks must stay subquadratic, got {asc_checks}"
    );

    // Reverse order forces every range query to inspect a successor key and stop immediately.
    let _ = work_counts::take();
    let mut desc = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    for i in (0..TOUCHED_CAP).rev() {
        let cookie = (i + 1) as u32;
        let from = PathBuf::from(format!("work/a{i:04}"));
        let to = PathBuf::from(format!("work/b{i:04}"));
        desc.depart_event(&mut moves, from, MOVED_FROM, cookie);
        desc.arrive_event(&mut moves, &to, MOVED_TO, cookie);
    }
    desc.flush_moves(moves);
    let (desc_checks, _) = work_counts::take();
    assert!(!desc.may_link());
    assert_eq!(desc.moved.len(), TOUCHED_CAP);
    assert_eq!(
        desc_checks,
        TOUCHED_CAP - 1,
        "descending 4096-rename prefix checks must inspect at most one non-matching key per depart"
    );

    // Parent departure invalidates all descendant moves while keeping sibling prefixes intact.
    let mut pending = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    let mut cookie = 1u32;
    for i in 0..64 {
        let from = PathBuf::from(format!("dir/sub/f{i:02}"));
        let to = PathBuf::from(format!("dst/f{i:02}"));
        pending.depart_event(&mut moves, from, MOVED_FROM, cookie);
        pending.arrive_event(&mut moves, &to, MOVED_TO, cookie);
        cookie += 1;
    }
    let siblings = [
        ("dir!/keep", "dst/bang"),
        ("dir-sibling/keep", "dst/dash"),
        ("dir2/keep", "dst/two"),
        ("other/keep", "dst/other"),
    ];
    for (from, to) in siblings {
        pending.depart_event(&mut moves, PathBuf::from(from), MOVED_FROM, cookie);
        pending.arrive_event(&mut moves, Path::new(to), MOVED_TO, cookie);
        cookie += 1;
    }
    pending.flush_moves(moves);

    let _ = work_counts::take();
    pending.depart(PathBuf::from("dir"));
    let (evict_checks, _) = work_counts::take();
    assert_eq!(
        evict_checks, 65,
        "must visit 64 descendants plus 1 boundary key"
    );
    assert_eq!(pending.moved.len(), siblings.len());
    for i in 0..64 {
        assert!(!pending
            .moved
            .contains_key(Path::new(&format!("dir/sub/f{i:02}"))));
    }
    for (from, to) in siblings {
        assert_eq!(pending.moved.get(Path::new(from)), Some(&PathBuf::from(to)));
    }

    // Descendant move invalidated by parent departure must fail closed; sibling still relocates.
    let mut invalidated = FileArrivals::default();
    invalidated.record(Path::new("dir/sub/f00"));
    let _ = invalidated.check_departures(&pending, false, &[]);
    assert!(invalidated.may_link());

    let mut preserved = FileArrivals::default();
    preserved.record(Path::new("dir-sibling/keep"));
    let relocated =
        preserved.check_departures(&pending, false, &[PathBuf::from("dir-sibling/keep")]);
    assert!(!preserved.may_link());
    assert_eq!(relocated, vec![PathBuf::from("dst/dash")]);
}

#[test]
fn split_burst_missing_lookup_avoids_quadratic_scan() {
    let mut first = FileArrivals::default();
    let mut pending = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    let mut missing = Vec::with_capacity(TOUCHED_CAP / 2);

    for i in 0..TOUCHED_CAP {
        let path = PathBuf::from(format!("work/p{i:04}"));
        first.record(&path);
        if i % 2 == 0 {
            let cookie = (i + 1) as u32;
            let dst = PathBuf::from(format!("work/r{i:04}"));
            pending.depart_event(&mut moves, path.clone(), MOVED_FROM, cookie);
            pending.arrive_event(&mut moves, &dst, MOVED_TO, cookie);
            missing.push(path);
        }
    }
    pending.flush_moves(moves);

    let _ = work_counts::take();
    let relocated = first.check_departures(&pending, false, &missing);
    let (_, missing_cmps) = work_counts::take();
    assert!(!first.may_link());
    assert_eq!(relocated.len(), TOUCHED_CAP / 2);
    assert!(
        missing_cmps > 0 && missing_cmps < 100_000,
        "4096-arrival/2048-relocated missing lookup must stay subquadratic, got {missing_cmps}"
    );

    // An untouched arrival that is present in missing must still fail closed.
    let mut vanished = FileArrivals::default();
    vanished.record(Path::new("work/p0000"));
    vanished.record(Path::new("work/p0001"));
    let empty = FileArrivals::default();
    let _ = vanished.check_departures(&empty, false, &[PathBuf::from("work/p0001")]);
    assert!(vanished.may_link());
}

#[test]
fn cap_overflow_above_touched_cap_fails_closed() {
    // Arrivals overflow (> TOUCHED_CAP).
    let mut arrivals = FileArrivals::default();
    for i in 0..TOUCHED_CAP {
        arrivals.record(Path::new(&format!("a{i:04}")));
    }
    assert!(!arrivals.may_link());
    assert_eq!(arrivals.paths.len(), TOUCHED_CAP);
    arrivals.record(Path::new("a4096"));
    assert!(arrivals.may_link());

    // Departures overflow (> TOUCHED_CAP) without arrivals loses departure tracking and fails next arrival.
    let mut departures = FileArrivals::default();
    for i in 0..TOUCHED_CAP {
        departures.depart(PathBuf::from(format!("d{i:04}")));
    }
    assert!(!departures.may_link());
    assert!(!departures.lost_departures);
    departures.depart(PathBuf::from("d4096"));
    assert!(departures.lost_departures);
    departures.record(Path::new("fresh"));
    assert!(departures.may_link());

    // Departures overflow while an arrival is tracked fails closed immediately.
    let mut with_arrival = FileArrivals::default();
    with_arrival.record(Path::new("keep"));
    for i in 0..TOUCHED_CAP {
        with_arrival.depart(PathBuf::from(format!("d{i:04}")));
    }
    assert!(!with_arrival.may_link());
    with_arrival.depart(PathBuf::from("d4096"));
    assert!(with_arrival.may_link());

    // Existing-move overflow (> TOUCHED_CAP) fails closed on split-burst check.
    let mut pending = FileArrivals::default();
    let mut moves = PendingFileMoves::default();
    for i in 0..=TOUCHED_CAP {
        let cookie = (i + 1) as u32;
        pending.depart_event(
            &mut moves,
            PathBuf::from(format!("m{i:04}")),
            MOVED_FROM,
            cookie,
        );
        pending.arrive_event(&mut moves, Path::new(&format!("t{i:04}")), MOVED_TO, cookie);
    }
    pending.flush_moves(moves);
    assert!(pending.may_link());
    let mut earlier = FileArrivals::default();
    earlier.record(Path::new("m4096"));
    let _ = earlier.check_departures(&pending, false, &[PathBuf::from("m4096")]);
    assert!(earlier.may_link());

    // move_arrival departure cap overflow fails closed.
    let mut move_cap = FileArrivals::default();
    for i in 0..TOUCHED_CAP {
        move_cap.depart(PathBuf::from(format!("x{i:04}")));
    }
    move_cap.record(Path::new("src"));
    move_cap.move_arrival(Path::new("src"), PathBuf::from("dst"));
    assert!(move_cap.may_link());
}
