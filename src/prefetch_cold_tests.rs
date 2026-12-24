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
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let _ = fs::remove_file(entry.path());
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn manifest(library: &str) -> String {
    format!(r#"{{"file_format_version":"1.0.1","ICD":{{"library_path":"{library}"}}}}"#)
}

#[test]
fn a_binary_queues_its_read_only_text_and_writable_segments() {
    let file = fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let segments = load_segments(&file);
    assert!(segments.len() >= 3, "{segments:?}");
    assert!(segments.iter().any(|segment| segment.text));
    assert!(segments.iter().any(|segment| !segment.text));
    assert!(segments.iter().all(|segment| segment.length > 0));
}

#[test]
fn a_file_that_is_not_an_elf64_binary_queues_nothing() {
    let dir = Dir::new("elf");
    let mut header = vec![0u8; ELF_HEADER_BYTES];
    header[..6].copy_from_slice(b"\x7fELF\x02\x01");
    // One program header of 56 bytes, placed past the end of the file.
    header[32] = 200;
    header[54] = 56;
    header[56] = 1;
    let cut = dir.0.join("cut");
    fs::write(&cut, header).unwrap();
    for path in [
        dir.write("short", "ELF"),
        dir.write("text", &"x".repeat(200)),
        cut,
    ] {
        assert_eq!(load_segments(&fs::File::open(path).unwrap()), []);
    }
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
