use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const INPUT: &str = "/in/a.url";
const OUTPUT: &str = "/out/t.png";

fn exec_file(path: &Path, mode: u32) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    path.to_path_buf()
}

fn binds_for(program: &Path) -> Option<Vec<String>> {
    program_binds(program, Path::new(INPUT), Path::new(OUTPUT))
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_program_the_jail_reaches_binds_nothing() {
    assert_eq!(
        rows(
            Path::new("/usr/bin/convert"),
            Path::new("/usr/bin/convert"),
            &[]
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        rows(Path::new("/bin/sh"), Path::new("/usr/bin/bash"), &[]),
        Vec::<String>::new()
    );
    assert_eq!(binds_for(Path::new("/usr/bin/sh")), Some(Vec::new()));
}

#[test]
fn nix_thumbnailers_use_the_existing_mounts() {
    let target = Path::new("/nix/store/hash-thumbnailer/bin/thumbnailer");
    for program in [target, Path::new("/run/current-system/sw/bin/thumbnailer")] {
        assert!(rows(program, target, &[target.to_path_buf()]).is_empty());
    }
}

#[test]
fn a_link_out_of_usr_binds_its_target_at_itself() {
    assert_eq!(
        rows(Path::new("/usr/bin/t"), Path::new("/opt/t/bin/t"), &[]),
        strings(&["--ro-bind", "/opt/t/bin/t", "/opt/t/bin/t"])
    );
}

#[test]
fn a_program_outside_usr_binds_its_target_under_its_own_name() {
    assert_eq!(
        rows(
            Path::new("/home/u/.local/bin/t"),
            Path::new("/home/u/.local/bin/t"),
            &[]
        ),
        strings(&["--ro-bind", "/home/u/.local/bin/t", "/home/u/.local/bin/t"])
    );
    assert_eq!(
        rows(Path::new("/home/u/bin/t"), Path::new("/usr/bin/t"), &[]),
        strings(&["--ro-bind", "/usr/bin/t", "/home/u/bin/t"])
    );
}

#[test]
fn a_symlinked_program_binds_its_target_at_the_link_path() {
    let d = TestDir::new("thumbbind-link");
    let real = exec_file(&d.join("real/tool"), 0o755);
    std::fs::create_dir_all(d.join("link")).unwrap();
    let link = d.join("link/tool");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let want = strings(&[
        "--ro-bind",
        &real.to_string_lossy(),
        &link.to_string_lossy(),
    ]);
    assert_eq!(binds_for(&link), Some(want.clone()));
    let inner = vec![link.to_string_lossy().to_string(), "%i".to_string()];
    let argv = wrap(&inner, Path::new(INPUT), Path::new(OUTPUT)).unwrap();
    assert!(
        argv.windows(3).any(|w| w == want.as_slice()),
        "the target is not bound at the link: {:?}",
        argv
    );
    assert_eq!(
        argv[argv.len() - 2],
        link.to_string_lossy(),
        "argv[0] is still the link path"
    );
}

#[test]
fn a_link_chain_out_of_usr_binds_its_target_at_every_hop() {
    let d = TestDir::new("thumbbind-chain");
    let real = exec_file(&d.join("opt/v1/bin/t"), 0o755);
    std::os::unix::fs::symlink(d.join("opt/v1"), d.join("opt/current")).unwrap();
    std::fs::create_dir_all(d.join("opt/bin")).unwrap();
    std::os::unix::fs::symlink("../current/bin/t", d.join("opt/bin/t")).unwrap();
    std::fs::create_dir_all(d.join("l")).unwrap();
    let first = d.join("l/t");
    std::os::unix::fs::symlink(d.join("opt/bin/t"), &first).unwrap();
    let hops = hops(&first);
    assert_eq!(
        hops,
        vec![d.join("opt/bin/t"), d.join("opt/current/bin/t")],
        "the chain, links and the directory link alike"
    );
    let target = std::fs::canonicalize(&real).unwrap();
    let bind_at = |at: &Path| {
        strings(&[
            "--ro-bind",
            &target.to_string_lossy(),
            &at.to_string_lossy(),
        ])
    };
    let want: Vec<String> = [
        d.join("opt/bin/t"),
        d.join("opt/current/bin/t"),
        target.clone(),
    ]
    .iter()
    .flat_map(|at| bind_at(at))
    .collect();
    assert_eq!(rows(Path::new("/usr/local/bin/t"), &target, &hops), want);
    assert_eq!(
        rows(
            Path::new("/usr/local/bin/t"),
            &target,
            &[PathBuf::from("/usr/lib/t")]
        ),
        bind_at(&target),
        "a hop the jail has already binds nothing"
    );
    assert_eq!(
        rows(
            Path::new("/usr/local/bin/t"),
            Path::new("/usr/lib/t"),
            &[PathBuf::from("/usr/lib/t")]
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        rows(
            Path::new("/usr/local/bin/t"),
            Path::new("/usr/lib/t"),
            &[PathBuf::from("/opt/x/t")]
        ),
        strings(&["--ro-bind", "/usr/lib/t", "/opt/x/t"]),
        "a chain that returns to /usr still needs its middle"
    );
    assert_eq!(
        binds_for(&first),
        Some(bind_at(&first)),
        "outside the jail's roots the program itself is the one bind"
    );
}

#[test]
fn a_program_that_is_not_a_trusted_executable_file_is_refused() {
    let d = TestDir::new("thumbbind-refuse");
    let plain = exec_file(&d.join("plain"), 0o755);
    assert!(
        binds_for(&plain).is_some(),
        "the control: a private executable binds"
    );
    assert_eq!(binds_for(&d.join("sub-dir")), None, "a missing path");
    std::fs::create_dir_all(d.join("a-directory")).unwrap();
    assert_eq!(binds_for(&d.join("a-directory")), None, "a directory");
    assert_eq!(
        binds_for(&exec_file(&d.join("no-exec"), 0o644)),
        None,
        "no execute bit"
    );
    assert_eq!(
        binds_for(&exec_file(&d.join("group-writable"), 0o775)),
        None,
        "group writable"
    );
    assert_eq!(
        binds_for(&exec_file(&d.join("world-writable"), 0o757)),
        None,
        "world writable"
    );
}

#[test]
fn only_root_and_this_user_own_a_bound_program() {
    let d = TestDir::new("thumbbind-owner");
    let meta = std::fs::metadata(exec_file(&d.join("mine"), 0o755)).unwrap();
    assert!(trusted(&meta, meta.uid()));
    if meta.uid() != 0 {
        assert!(
            !trusted(&meta, meta.uid().wrapping_add(1)),
            "another user's file"
        );
    }
    // Root's half needs a file root owns: in a user namespace (cargo-west's PID namespace) root's files read as the overflow uid, and flea-ci's unwrapped run judges it.
    let sh = std::fs::metadata("/usr/bin/sh").unwrap();
    if sh.uid() == 0 {
        assert!(
            trusted(&sh, 4_000_000),
            "root's file is trusted whoever asks"
        );
    }
}

#[test]
fn a_kernel_path_is_never_bound() {
    assert_eq!(binds_for(Path::new("/proc/self/exe")), None);
    for p in ["/proc/1/x", "/dev/shm/x", "/sys/x"] {
        assert!(within(Path::new(p), &KERNEL), "{}", p);
    }
    assert!(
        !within(Path::new("/procession/x"), &KERNEL),
        "whole components only"
    );
}

#[test]
fn a_program_that_is_the_input_or_the_output_is_refused() {
    let d = TestDir::new("thumbbind-same");
    let tool = exec_file(&d.join("tool"), 0o755);
    assert!(program_binds(&tool, Path::new(INPUT), Path::new(OUTPUT)).is_some());
    assert_eq!(
        program_binds(&tool, &tool, Path::new(OUTPUT)),
        None,
        "the input"
    );
    assert_eq!(
        program_binds(&tool, Path::new(INPUT), &tool),
        None,
        "the output"
    );
}

#[path = "thumbbind_layout_tests.rs"]
mod layout;
