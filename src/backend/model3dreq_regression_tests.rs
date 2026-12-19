use super::*;
use crate::backend::{model3d::testdata, testdir::TestDir};

fn file(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(name);
    assert!(
        path.is_absolute()
            && path.starts_with(root)
            && !path
                .components()
                .any(|p| p == std::path::Component::ParentDir)
    );
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn cache_hit_is_available_while_thumbnail_parser_busy() {
    let dir = TestDir::new("model3d-cache-hit");
    let root = dir.path();
    let input = file(root, "part.obj", testdata::OBJ);
    let model = model3d::parse("obj", testdata::OBJ).unwrap();
    let mut bytes = Vec::new();
    model3d::wire::write(&model, &mut bytes).unwrap();
    let key = cache::key(&input, &std::fs::metadata(&input).unwrap());
    file(root, &format!("{key}.3d"), &bytes);
    let ticket = codereq::begin("model3d:look");
    let result = {
        let held_ticket = codereq::begin("model3d-regression-held");
        let _held = PARSING
            .enter(&held_ticket, true, Instant::now() + Duration::from_secs(1))
            .unwrap();
        let result = ensure_until(
            &input,
            root,
            None,
            &ticket,
            Instant::now() + Duration::from_millis(30),
            false,
        );
        drop(_held);
        held_ticket.discard();
        result
    };
    ticket.discard();
    assert!(
        result.is_ok(),
        "cached foreground preview: {:?}",
        result.err()
    );
}

#[test]
fn sweep_work_name_and_young_dead_control() {
    let dir = TestDir::new("model3d-sweep");
    let root = dir.path();
    let work = Work::new(root, "model3d").unwrap();
    let prefix = format!(".flea-work-model3d-{}-", std::process::id());
    assert!(work
        .dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(&prefix));
    let young = dir.join(".flea-work-model3d-4294967295-0");
    dir.assert_contains(&young);
    std::fs::create_dir(&young).unwrap();
    cache::evict(root);
    assert!(young.is_dir());
    dir.assert_contains(&work.dir);
    drop(work);
}
