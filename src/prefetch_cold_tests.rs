use super::*;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("flea-cold-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        for folder in ["fontconfig", "gpui-wgpu", "mesa_shader_cache", ""] {
            let dir = self.0.join(folder);
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let _ = fs::remove_file(entry.path());
            }
            let _ = fs::remove_dir(dir);
        }
    }
}

fn manifest(library: &str) -> String {
    format!(r#"{{"file_format_version":"1.0.1","ICD":{{"library_path":"{library}"}}}}"#)
}

#[test]
fn a_binary_queues_the_libraries_it_is_linked_with_and_theirs() {
    let queue = Queue::default();
    let binary = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    queue_binary(&queue, &binary);
    queue.run();
    let claimed = queue.claimed();
    assert!(claimed.contains(&binary));
    let libc = fs::canonicalize(find_library("libc.so.6").unwrap()).unwrap();
    assert!(claimed.contains(&libc), "{claimed:?}");
}

#[test]
fn a_driver_is_read_only_when_its_filter_is_known() {
    let asked = |filter: Option<String>| {
        let queue = Queue::default();
        queue_driver(&queue, || filter);
        queue.run();
        queue.claimed()
    };
    assert!(asked(None).is_empty());
    // A glob is an operator's own filter, so no driver is guessed from it.
    assert!(asked(Some("*".into())).is_empty());
}

#[test]
fn the_files_a_launch_reads_are_queued_once_from_every_folder() {
    let dir = Dir::new("read");
    for folder in ["fontconfig", "gpui-wgpu", "mesa_shader_cache"] {
        fs::create_dir_all(dir.0.join(folder)).unwrap();
    }
    let fonts = dir.write("fontconfig/a-le64.cache-12", "x");
    let link = dir.0.join("fontconfig/a-le64.cache-9");
    let _ = std::os::unix::fs::symlink(&fonts, link);
    let pipelines = dir.write("gpui-wgpu/pipeline-v1-8086-7d55.bin", "x");
    let index = dir.write("mesa_shader_cache/index", "x");
    let queue = Queue::default();
    let home = Home {
        cache: Some(dir.0.clone()),
        config: None,
        data: None,
    };
    queue_read_files(&queue, &home, true);
    queue.run();
    let own = fs::canonicalize(&dir.0).unwrap();
    let mut claimed = queue.claimed();
    claimed.retain(|path| path.starts_with(&own));
    assert_eq!(
        claimed,
        [fonts, pipelines.clone(), index.clone()].map(|path| fs::canonicalize(path).unwrap())
    );
    // When a recorded list already covers mmap'd font caches, only read-only caches stay queued.
    let recorded_queue = Queue::default();
    queue_read_files(&recorded_queue, &home, false);
    recorded_queue.run();
    let mut recorded_claimed = recorded_queue.claimed();
    recorded_claimed.retain(|path| path.starts_with(&own));
    assert_eq!(
        recorded_claimed,
        [pipelines, index].map(|path| fs::canonicalize(path).unwrap())
    );
}

#[test]
fn only_a_driver_the_loader_will_load_is_queued() {
    let dir = Dir::new("icd");
    dir.write("intel_icd.json", &manifest("/usr/lib/libvulkan_intel.so"));
    dir.write("lvp_icd.json", &manifest("/usr/lib/libvulkan_lvp.so"));
    dir.write("broken.json", "{");
    dir.write("notes.txt", &manifest("/usr/lib/other.so"));
    let dirs = [dir.0.clone(), dir.0.join("missing")];
    let intel = PathBuf::from("/usr/lib/libvulkan_intel.so");
    assert_eq!(
        driver_libraries(&dirs, "LVP_icd.json,nvidia_icd.json"),
        std::slice::from_ref(&intel)
    );
    assert_eq!(driver_libraries(&dirs, "").len(), 2);
    assert_eq!(driver_libraries(&dirs, "*lvp*"), Vec::<PathBuf>::new());
    assert_eq!(driver_library(&manifest("../lib/a.so")), None);
}

#[test]
fn the_pipeline_cache_is_found_by_its_name() {
    let dir = Dir::new("pipeline");
    let kept = dir.write("pipeline-v1-8086-7d55.bin", "x");
    dir.write("pipeline-v1-8086-7d55.bin.tmp", "x");
    dir.write("other.bin", "x");
    assert_eq!(files_named(&dir.0, pipeline_cache), [kept]);
}

#[test]
fn a_binary_is_read_by_the_share_its_kind_asks_for() {
    let parts = |kind, length, share: &Share| parts_of(kind, 4096, length, share);
    let share = Share {
        text: 100,
        read_only_head: 10,
        read_only_tail: 20,
    };
    assert_eq!(parts(Kind::Writable, 500, &share), [(4096, 500)]);
    assert_eq!(parts(Kind::Text, 500, &share), [(4096, 100)]);
    assert_eq!(
        parts(Kind::ReadOnly, 500, &share),
        [(4096, 10), (4096 + 480, 20)]
    );
    // A short segment is read once, with no byte asked for twice.
    assert_eq!(
        parts(Kind::ReadOnly, 25, &share),
        [(4096, 10), (4096 + 10, 15)]
    );
    assert_eq!(parts(Kind::ReadOnly, 8, &share), [(4096, 8)]);
    assert!(parts(Kind::Text, 0, &share).is_empty());
}
