use super::*;
use crate::backend::testdir::TestDir;

fn relist(arming: &mut Arming, watch: &TreeWatch, settled: &mut Settled, path: &Path) -> DirSize {
    let mut known = Known::new();
    known.pass = Some(arming.begin(watch));
    let size = known.pass.as_ref().unwrap().walk(path, &|| false, "");
    arming.land(&known, settled);
    size
}

#[test]
fn a_costly_tree_is_walked_every_time_and_armed_only_once_its_turn_comes() {
    let dir = TestDir::new("size-pass-arming");
    let tree = dir.dir("tree/inner");
    let tree = tree.parent().unwrap();
    let (watch, mut settled) = (TreeWatch::new(), Settled::default());
    let mut arming = Arming::default();
    let before = relist(&mut arming, &watch, &mut settled, tree);
    assert_eq!(settled.get(tree), Some(before.bytes));
    assert!(watch.held() > 0);

    let mut settled = Settled::default();
    let later = Instant::now() + LONGEST;
    arming.0.insert(tree.to_path_buf(), later);
    let generation = watch.generation();
    dir.file("tree/inner/new", "12345");
    let held = watch.held();
    let after = relist(&mut arming, &watch, &mut settled, tree);
    assert!(
        after.bytes >= before.bytes + 5,
        "the walk itself never waits"
    );
    assert_eq!((settled.get(tree), watch.held()), (None, held));

    // Wait for the old watch to see the write before arming the next walk.
    let deadline = Instant::now() + Duration::from_secs(5);
    while watch.generation() == generation {
        assert!(Instant::now() < deadline, "watch never saw the new file");
        std::thread::sleep(Duration::from_millis(5));
    }
    arming.0.insert(tree.to_path_buf(), Instant::now());
    relist(&mut arming, &watch, &mut settled, tree);
    assert_eq!(settled.get(tree), Some(after.bytes));
}

#[test]
fn a_costly_walk_waits_in_proportion_and_a_cheap_one_is_not_remembered() {
    let watch = TreeWatch::new();
    let mut arming = Arming::default();
    let mut known = Known::new();
    known.pass = Some(arming.begin(&watch));
    *known.pass.as_ref().unwrap().walked.lock().unwrap() = [(0, "a"), (40, "b"), (5000, "c")]
        .map(|(ms, path)| Walked {
            path: path.into(),
            bytes: 1,
            took: Duration::from_millis(ms),
            pins: None,
        })
        .into();
    arming.land(&known, &mut Settled::default());
    let left = |path: &str| arming.0.get(Path::new(path)).map(|at| *at - Instant::now());
    assert_eq!(left("a"), None);
    let costly = left("b").unwrap();
    assert!(
        costly <= Duration::from_secs(2) && costly > Duration::from_secs(1),
        "{costly:?}"
    );
    assert!(left("c").unwrap() <= LONGEST);
}

#[test]
fn the_watch_cap_follows_the_box_between_its_two_bounds() {
    use crate::backend::dirsizewatch::{cap_of, CAP};
    let caps = ["524288\n", "124000\n", "8192\n", "0", ""].map(cap_of);
    assert_eq!(caps, [65536, 15500, CAP, CAP, CAP]);
}
