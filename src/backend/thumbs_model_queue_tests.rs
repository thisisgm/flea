use super::*;

fn job(name: &str, mime: &str) -> Job {
    Job {
        replies: None,
        path: PathBuf::from(name),
        mtime: 0,
        trash_identity: None,
        mime: mime.into(),
        trace: None,
    }
}

#[test]
fn regular_pool_workers_skip_native_model_jobs_without_popping_them() {
    let mut jobs = VecDeque::from([
        job("old.stl", model::MIME),
        job("photo.webp", "image/webp"),
        job("new.stl", model::MIME),
    ]);
    assert_eq!(
        Pool::take(&mut jobs, false).unwrap().path,
        Path::new("photo.webp")
    );
    assert!(Pool::take(&mut jobs, false).is_none());
    assert_eq!(
        Pool::take(&mut jobs, true).unwrap().path,
        Path::new("new.stl")
    );
    assert_eq!(
        Pool::take(&mut jobs, true).unwrap().path,
        Path::new("old.stl")
    );
}
