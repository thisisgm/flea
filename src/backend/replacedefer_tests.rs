// Regression tests for linear Deferred::settle, duplicate-path semantics and folds caching.
use super::*;
use crate::backend::fatnames::casefold;
use crate::backend::testdir::TestDir;
use crate::backend::trash::Entry;

fn step(original: &Path, uri: &str) -> Step {
    Step::Trashed(Entry {
        original: original.to_path_buf(),
        uri: uri.to_string(),
        before: Vec::new(),
        trashed_at: String::new(),
        folder: None,
    })
}

fn entry(original: &Path, uri: &str) -> Entry {
    Entry {
        original: original.to_path_buf(),
        uri: uri.to_string(),
        before: Vec::new(),
        trashed_at: String::new(),
        folder: None,
    }
}

fn run_settle(
    trashed: Vec<(PathBuf, String)>,
    home: HashMap<PathBuf, String>,
    before: Option<Vec<Entry>>,
    after: Option<Vec<Entry>>,
    steps: &mut [Step],
) {
    let mut deferred = Deferred::begin();
    deferred.before = before;
    deferred.listed = deferred.before.is_some();
    deferred.trashed = trashed;
    deferred.home = home;
    if let Some(after) = after {
        let lines: String = after
            .iter()
            .map(|e| format!("{}\t{}\n", e.uri, e.original.display()))
            .collect();
        let out = std::process::Output {
            status: std::os::unix::process::ExitStatusExt::from_raw(0),
            stdout: lines.into_bytes(),
            stderr: Vec::new(),
        };
        crate::backend::trash::STAND_IN.with(|slot| {
            *slot.borrow_mut() = Some(std::rc::Rc::new(move |args: &[&str]| {
                if matches!(args, ["trash", "--list"]) {
                    Some(out.clone())
                } else {
                    None
                }
            }));
        });
        let _guard = crate::backend::collide::tests::StandIn;
        deferred.settle(steps).expect("deferred settle");
    } else {
        crate::backend::trash::STAND_IN.with(|slot| {
            *slot.borrow_mut() = Some(std::rc::Rc::new(|_: &[&str]| None));
        });
        let _guard = crate::backend::collide::tests::StandIn;
        deferred.settle(steps).expect("deferred settle");
    }
}

// A batch of N home-Trash replaces must visit each step and path O(1) times, never O(N^2).
#[test]
fn settle_work_stays_linear_in_the_replaced_count() {
    const N: usize = 3_000;
    let paths: Vec<PathBuf> = (0..N)
        .map(|i| PathBuf::from(format!("/d/f_{i:06}")))
        .collect();
    let home: HashMap<PathBuf, String> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| (p.clone(), format!("trash:///{i}")))
        .collect();
    let trashed: Vec<(PathBuf, String)> = paths
        .iter()
        .map(|p| (p.clone(), "2026-01-01T00:00:00".to_string()))
        .collect();
    let mut steps: Vec<Step> = paths.iter().map(|p| step(p, "")).collect();
    let _ = test_take_settle_visits();
    run_settle(trashed, home, None, None, &mut steps);
    let visits = test_take_settle_visits();
    assert!(
        visits <= N * 6,
        "settle visited {visits} entries for {N} home replaces"
    );
    for (i, s) in steps.iter().enumerate() {
        let Step::Trashed(e) = s else {
            panic!("not a trash step");
        };
        assert_eq!(e.uri, format!("trash:///{i}"));
    }
}

// The gio settle path keeps the same linear bound and fills every unattributed step.
#[test]
fn gio_settle_work_stays_linear_in_the_replaced_count() {
    const N: usize = 3_000;
    let paths: Vec<PathBuf> = (0..N)
        .map(|i| PathBuf::from(format!("/d/g_{i:06}")))
        .collect();
    let after: Vec<Entry> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| entry(p, &format!("trash:///{i}")))
        .collect();
    let trashed: Vec<(PathBuf, String)> = paths
        .iter()
        .map(|p| (p.clone(), "2026-01-01T00:00:00".to_string()))
        .collect();
    let mut steps: Vec<Step> = paths.iter().map(|p| step(p, "")).collect();
    let _ = test_take_settle_visits();
    run_settle(
        trashed,
        HashMap::default(),
        Some(Vec::new()),
        Some(after),
        &mut steps,
    );
    let visits = test_take_settle_visits();
    assert!(
        visits <= N * 6,
        "gio settle visited {visits} entries for {N} replaces"
    );
    for (i, s) in steps.iter().enumerate() {
        let Step::Trashed(e) = s else {
            panic!("not a trash step");
        };
        assert_eq!(e.uri, format!("trash:///{i}"));
    }
}

// When the settle list fails, falling back to before-URIs stays linear in |before| + |trashed|.
#[test]
fn gio_settle_fallback_stays_linear_when_after_list_fails() {
    const N: usize = 2_000;
    let paths: Vec<PathBuf> = (0..N)
        .map(|i| PathBuf::from(format!("/d/b_{i:06}")))
        .collect();
    let before: Vec<Entry> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| entry(p, &format!("trash:///old-{i}")))
        .collect();
    let trashed: Vec<(PathBuf, String)> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            (
                p.clone(),
                format!("2026-01-01T00:{:02}:{:02}", (i / 60) % 60, i % 60),
            )
        })
        .collect();
    let mut steps: Vec<Step> = paths.iter().map(|p| step(p, "")).collect();
    let _ = test_take_settle_visits();
    run_settle(
        trashed.clone(),
        HashMap::default(),
        Some(before),
        None,
        &mut steps,
    );
    let visits = test_take_settle_visits();
    assert!(
        visits <= N * 6,
        "fallback settle visited {visits} entries for {N} replaces"
    );
    for (i, s) in steps.iter().enumerate() {
        let Step::Trashed(e) = s else {
            panic!("not a trash step");
        };
        assert_eq!(e.uri, "");
        assert_eq!(e.before, [format!("trash:///old-{i}")]);
        assert_eq!(e.trashed_at, trashed[i].1);
    }
}

// A path replaced twice in one batch preserves the exact step choice of the linear scan.
#[test]
fn settle_keeps_the_same_choice_for_a_path_replaced_twice() {
    let dst = PathBuf::from("/d/same.txt");
    let before = vec![entry(&dst, "trash:///old")];
    let after = vec![
        entry(&dst, "trash:///old"),
        entry(&dst, "trash:///new1"),
        entry(&dst, "trash:///new2"),
    ];

    // Two gio trashes fill the first empty step, then the next empty step.
    let mut steps = vec![step(&dst, ""), step(&dst, "")];
    run_settle(
        vec![(dst.clone(), "t1".into()), (dst.clone(), "t2".into())],
        HashMap::default(),
        Some(before.clone()),
        Some(after.clone()),
        &mut steps,
    );
    let uris: Vec<&str> = steps
        .iter()
        .map(|s| match s {
            Step::Trashed(e) => e.uri.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(uris, ["trash:///new1", "trash:///new1"]);

    // A step whose URI a put-back already filled keeps it, and the next empty step takes the new one.
    let mut steps = vec![step(&dst, "trash:///kept"), step(&dst, "")];
    run_settle(
        vec![(dst.clone(), "t1".into())],
        HashMap::default(),
        Some(before.clone()),
        Some(after.clone()),
        &mut steps,
    );
    let uris: Vec<&str> = steps
        .iter()
        .map(|s| match s {
            Step::Trashed(e) => e.uri.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(uris, ["trash:///kept", "trash:///new1"]);

    // Two home Trash entries for one path both update the first Trashed step, leaving a later step empty.
    let mut home = HashMap::default();
    home.insert(dst.clone(), "trash:///home".to_string());
    let mut steps = vec![step(&dst, ""), step(&dst, "")];
    run_settle(
        vec![(dst.clone(), "t1".into()), (dst.clone(), "t2".into())],
        home.clone(),
        None,
        None,
        &mut steps,
    );
    let uris: Vec<&str> = steps
        .iter()
        .map(|s| match s {
            Step::Trashed(e) => e.uri.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(uris, ["trash:///home", ""]);

    // A path present in home keeps taking the home URI even when gio lists exist.
    let mut steps = vec![step(&dst, ""), step(&dst, "")];
    run_settle(
        vec![(dst.clone(), "t1".into()), (dst.clone(), "t2".into())],
        home,
        Some(before.clone()),
        Some(after),
        &mut steps,
    );
    let uris: Vec<&str> = steps
        .iter()
        .map(|s| match s {
            Step::Trashed(e) => e.uri.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(uris, ["trash:///home", ""]);

    // Missing new entry keeps before-URIs and the newest start time on the first empty step.
    let mut steps = vec![step(&dst, "")];
    run_settle(
        vec![(dst.clone(), "t1".into()), (dst.clone(), "t2".into())],
        HashMap::default(),
        Some(before),
        Some(Vec::new()),
        &mut steps,
    );
    let Step::Trashed(e) = &steps[0] else {
        panic!("not a trash step");
    };
    assert_eq!(e.uri, "");
    assert_eq!(e.before, ["trash:///old"]);
    assert_eq!(e.trashed_at, "t2");
}

// attribute reads the first home entry for a path and trashed_at returns the newest start time.
#[test]
fn attribute_uses_the_first_home_uri_and_newest_time() {
    let mut d = Deferred::begin();
    let path = Path::new("/d/a");
    d.keep_home(path, entry(path, "trash:///one"));
    d.keep_home(path, entry(path, "trash:///two"));
    assert_eq!(d.attribute(path).uri, "trash:///one");
    assert_eq!(d.trashed_at(path), d.newest[path]);
}

// Deferred::spelled probes casefold::folds once per (dir, dev, ino) and re-probes if the folder is swapped for a symlink.
#[test]
fn spelled_caches_folds_per_folder_and_reprobes_on_symlink_swap() {
    let d = TestDir::new("deferred-folds-cache");
    let target_a = d.dir("a");
    let target_b = d.dir("b");
    let slot = d.path().join("slot");
    std::os::unix::fs::symlink(&target_a, &slot).unwrap();
    for i in 0..30 {
        d.file(&format!("a/f{i}.txt"), "x");
    }
    let mut deferred = Deferred::begin();
    let _ = casefold::test_take_folds_probes();
    for i in 0..30 {
        let p = slot.join(format!("f{i}.txt"));
        assert_eq!(deferred.spelled(&p), p);
    }
    assert_eq!(
        casefold::test_take_folds_probes(),
        1,
        "30 files in one folder probe folds once"
    );

    // Swapping the folder for a symlink to another folder changes (dev, ino) and forces a fresh probe.
    std::fs::remove_file(&slot).unwrap();
    std::os::unix::fs::symlink(&target_b, &slot).unwrap();
    d.file("b/f0.txt", "x");
    let p = slot.join("f0.txt");
    assert_eq!(deferred.spelled(&p), p);
    assert_eq!(
        casefold::test_take_folds_probes(),
        1,
        "a folder swap to another inode re-probes folds"
    );
}
