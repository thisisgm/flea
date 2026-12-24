use super::*;
use crate::backend::testdir::TestDir;

fn range(path: &str) -> Range {
    Range {
        path: path.into(),
        offset: 0,
        length: 4096,
    }
}

#[test]
fn a_list_names_the_window_it_was_recorded_for_until_that_binary_changes() {
    let dir = TestDir::new("prefetch-window");
    let binary = dir.file("flea-gui", "one");
    let list = dir.join("prefetch");
    let window = window_identity(&binary).unwrap();
    write_list(&list, &format!("shell 4242 77 {window}"), &[range("/a")]);
    assert_eq!(recorded_by(&list).as_deref(), Some("shell 4242 77"));
    assert_eq!(recorded_window(&list), window_identity(&binary));
    dir.file("flea-gui", "another size");
    assert_ne!(recorded_window(&list), window_identity(&binary));
    // A backend's list names no window, so it never passes for this binary's.
    write_list(&list, "shell 4242 78", &[range("/a")]);
    assert_eq!(recorded_window(&list), None);
}

#[test]
fn only_a_known_launch_line_makes_a_list_ours_to_replace() {
    let text = |line: &str| format!("{HEADER}\n{line}\n0 4096 /a\n");
    for ours in ["shell 1 2", "shell 1 2 window 3 4 5 6"] {
        assert!(valid_list(&text(ours)), "{ours}");
    }
    for other in [
        "shell 1",
        "shell 1 2 window",
        "shell 1 2 window 3 4 5",
        "shell 1 2 window 3 4 5 x",
        "shell 1 2 pane 3 4 5 6",
        "qs 1 2",
    ] {
        assert!(!valid_list(&text(other)), "{other}");
    }
    assert!(!valid_list(&format!("{HEADER}\nshell 1 2\n0 0 /a\n")));
    assert!(!valid_list(&format!("{HEADER}\nshell 1 2\n0 1 a\n")));
}

#[test]
fn the_driver_and_its_libraries_go_ahead_of_the_recorded_order() {
    let mut text = format!("{HEADER}\nshell 1 2\n");
    for path in [
        "/f/a.ttf",
        "/usr/bin/flea-gui",
        "/usr/lib/libc.so.6",
        "/usr/lib/libSPIRV-Tools.so",
        "/usr/lib/libstdc++.so.6.0.35",
        "/usr/lib/libvulkan_intel.so",
    ] {
        text.push_str(&format!("0 4096 {path}\n8192 4096 {path}\n"));
    }
    let files = by_file(&text);
    let order: Vec<_> = files.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        order,
        [
            "/usr/lib/libvulkan_intel.so",
            "/usr/lib/libstdc++.so.6.0.35",
            "/usr/lib/libSPIRV-Tools.so",
            "/usr/bin/flea-gui",
            "/f/a.ttf",
            "/usr/lib/libc.so.6",
        ]
    );
    assert_eq!(files[0].1, [(0, 4096), (8192, 4096)]);
}

#[test]
fn a_list_for_another_window_is_not_used_and_an_upgraded_one_keeps_its_libraries() {
    let dir = TestDir::new("prefetch-queue");
    let binary = fs::canonicalize(dir.file("flea-gui", "not an elf file")).unwrap();
    let library = fs::canonicalize(dir.file("libone.so", "x")).unwrap();
    let list = dir.join("prefetch");
    let ranges = [&binary, &library].map(|path| range(path.to_str().unwrap()));
    write_list(&list, "shell 1 2 window 1 1 1 1", &ranges);
    let jobs = Queue::default();
    assert!(!queue(&jobs, &list, Path::new("/usr/bin/other")));
    assert!(!queue(&jobs, &dir.join("missing"), &binary));
    jobs.run();
    assert!(jobs.claimed().is_empty());
    assert!(queue(&jobs, &list, &binary));
    jobs.run();
    assert_eq!(jobs.claimed(), [binary, library]);
}
