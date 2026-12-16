//! Inspect the real worker from an ancestor user namespace without changing its dump policy.
use super::{capable, decoded, repo, Dir, Mode};
use flea_gui::g2::quick_look_overlay::{decode, jail};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const HEIF_LIBS: &[&str] = &[
    "libheif",
    "libde265",
    "libdav1d",
    "libaom",
    "libx265",
    "libSvtAv1",
];

#[test]
fn jpeg_does_not_preload_heif_in_the_worker() {
    if !capable() {
        return;
    }
    let mut command = Command::new("unshare");
    command.args(["--user", "--map-root-user", "--"]);
    command.arg(std::env::current_exe().unwrap());
    crate::child::run_child_command("g2_pv1_jail::lazy::lazy_decoders_child", command)
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
#[ignore = "run inside the observer user namespace"]
fn lazy_decoders_child() {
    let has_heif = decode::heif_present(decode::LIBHEIF);
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let temp = Dir::new();
    let jpeg = temp.path("photo.jpg");
    image::RgbImage::from_pixel(40, 30, image::Rgb([12, 34, 56]))
        .save(&jpeg)
        .unwrap();
    assert_eq!(decoded(&jpeg, (40, 30), Mode::First), Ok(vec![(40, 30)]));
    let pid = worker_pid();
    if has_heif {
        // Give the old idle loader time to map libheif after the JPEG reply.
        std::thread::sleep(Duration::from_millis(300));
        let maps = heif_maps(pid);
        assert!(maps.is_empty(), "JPEG-only worker mapped {maps:?}");
    }

    let svg = repo("src/backend/imageformats_fixtures/image-svg.svg");
    assert!(decoded(&svg, (64, 64), Mode::Vector).is_ok());
    if has_heif {
        let avif = repo("src/backend/imageformats_fixtures/image-avif.avif");
        assert!(decoded(&avif, (16, 16), Mode::Heif).is_ok());
        let maps = heif_maps(pid);
        assert!(
            maps.iter().any(|name| name.starts_with(decode::LIBHEIF)),
            "AVIF worker did not map libheif: {maps:?}"
        );
    }
    assert_eq!(worker_pid(), pid, "JPEG, SVG and AVIF use the same worker");
}

fn heif_maps(pid: u32) -> Vec<String> {
    fs::read_to_string(format!("/proc/{pid}/maps"))
        .expect("worker mappings")
        .lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .filter_map(|path| path.rsplit('/').next())
        .filter(|name| HEIF_LIBS.iter().any(|library| name.starts_with(library)))
        .map(str::to_owned)
        .collect()
}

fn worker_pid() -> u32 {
    let mut pending = vec![std::process::id()];
    while let Some(pid) = pending.pop() {
        let proc = PathBuf::from(format!("/proc/{pid}"));
        if fs::read(proc.join("cmdline"))
            .is_ok_and(|args| args == b"/flea-preview\0--preview-worker\0")
        {
            return pid;
        }
        if let Ok(tasks) = fs::read_dir(proc.join("task")) {
            for task in tasks.flatten() {
                if let Ok(children) = fs::read_to_string(task.path().join("children")) {
                    pending.extend(
                        children
                            .split_whitespace()
                            .filter_map(|child| child.parse::<u32>().ok()),
                    );
                }
            }
        }
    }
    panic!("no preview worker descended from the test process");
}
