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
        Path::new("old.stl")
    );
    assert_eq!(
        Pool::take(&mut jobs, true).unwrap().path,
        Path::new("new.stl")
    );
}

#[test]
fn rows_are_taken_from_the_top_and_a_later_ask_never_passes_them() {
    for model_worker in [false, true] {
        let visible = ["row0.mp4", "row1.jpg", "row2.mp4"];
        let mut jobs: VecDeque<Job> = visible.iter().map(|name| job(name, "video/mp4")).collect();
        assert_eq!(
            Pool::take(&mut jobs, model_worker).unwrap().path,
            Path::new("row0.mp4")
        );
        // A row further down is asked while the first ones still wait.
        jobs.push_back(job("row40.mp4", "video/mp4"));
        let rest: Vec<_> = std::iter::from_fn(|| Pool::take(&mut jobs, model_worker))
            .map(|job| job.path)
            .collect();
        assert_eq!(
            rest,
            ["row1.jpg", "row2.mp4", "row40.mp4"].map(PathBuf::from)
        );
    }
}
