use super::*;

// A marked directory under the cwd, gitignored, removed on drop only while its marker and name are intact.
struct RelativeDir(PathBuf);

impl RelativeDir {
    fn new() -> RelativeDir {
        let path = std::env::current_dir()
            .unwrap()
            .join(".superpowers/tmp")
            .join(format!(
                "flea-test-thumbbind-relative-{}",
                std::process::id()
            ));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(".flea-test-sandbox"), b"flea test sandbox\n").unwrap();
        RelativeDir(path)
    }
}

impl Drop for RelativeDir {
    fn drop(&mut self) {
        if self.0.is_absolute()
            && self.0.join(".flea-test-sandbox").is_file()
            && self
                .0
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("flea-test-"))
        {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn the_jail_keeps_exactly_one_writable_bind_and_the_inner_argv_last() {
    let d = TestDir::new("thumbbind-argv");
    let tool = exec_file(&d.join("bin/tool"), 0o755);
    let inner = vec![
        tool.to_string_lossy().to_string(),
        INPUT.to_string(),
        OUTPUT.to_string(),
        "256".to_string(),
    ];
    let argv = wrap(&inner, Path::new(INPUT), Path::new(OUTPUT)).unwrap();
    assert_eq!(argv.iter().filter(|a| a.as_str() == "--bind").count(), 1);
    assert_eq!(&argv[argv.len() - inner.len()..], inner.as_slice());
    let status = argv.iter().position(|a| a == "--json-status-fd").unwrap();
    let bound = argv
        .windows(2)
        .position(|w| w[0] == "--ro-bind" && w[1] == tool.to_string_lossy())
        .unwrap();
    assert!(
        bound < status,
        "the program bind sits before the status flag and the inner argv"
    );
    assert_eq!(argv[0], "prlimit");
}

#[test]
fn a_program_in_usr_gets_the_unchanged_jail_and_an_empty_inner_argv_is_refused() {
    let inner = vec![
        "/usr/bin/sh".to_string(),
        "-c".to_string(),
        "true".to_string(),
    ];
    let mut want = sandbox::wrap(&inner, Path::new(INPUT), Path::new(OUTPUT));
    sandbox::add_status(&mut want, inner.len());
    assert_eq!(
        wrap(&inner, Path::new(INPUT), Path::new(OUTPUT)),
        Some(want)
    );
    assert_eq!(wrap(&[], Path::new(INPUT), Path::new(OUTPUT)), None);
}

#[test]
fn a_relative_or_dotted_program_path_is_refused() {
    let d = TestDir::new("thumbbind-relative");
    let tool = exec_file(&d.join("sub/tool"), 0o755);
    assert_eq!(binds_for(Path::new("tool")), None);
    assert_eq!(binds_for(&d.join("sub/../sub/tool")), None);
    assert!(binds_for(&tool).is_some());
    // An executable this test builds at 0755 under the cwd, so only the is_absolute check can refuse the relative spelling and no checkout mode matters.
    let home = RelativeDir::new();
    let built = exec_file(&home.0.join("tool"), 0o755);
    let relative = built
        .strip_prefix(std::env::current_dir().unwrap())
        .unwrap();
    assert!(
        binds_for(&built).is_some(),
        "the control: the same file by its absolute path binds"
    );
    assert_eq!(binds_for(relative), None);
}

// A marked directory under the cwd, gitignored, removed on drop only while its marker and name are intact.
