use super::*;
use crate::backend::archivework::workhome::{
    test_force_network_mount, test_force_off_mount, test_local_roots, test_take_last,
    work_local_if_remote,
};
use crate::backend::fifotest::{mkfifo, within};
use crate::backend::testdir::TestDir;
use std::process::Command;

fn has_tool(tool: &str, probe: &str) -> bool {
    Command::new(tool)
        .arg(probe)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn magick(args: &[&str]) -> String {
    let out = Command::new("magick").args(args).output().expect("magick");
    assert!(
        out.status.success(),
        "magick {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_cmd(argv: &[String]) {
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .expect("spawn");
    assert!(
        out.status.success(),
        "{argv:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn make_16bit_pair(dir: &TestDir) -> (PathBuf, PathBuf) {
    let (png16, rgba) = (dir.join("deep16.png"), dir.join("alpha.png"));
    // Non-half-float 16-bit RGB (12345, 23456, 34567) at 120x90 so -resize runs.
    let out16 = format!("PNG48:{}", png16.to_string_lossy());
    magick(&[
        "-size",
        "120x90",
        "-depth",
        "16",
        "xc:#30395BA08707",
        &out16,
    ]);
    let grad = "gradient:rgba(255,0,0,0.3)-rgba(0,0,255,0.8)";
    magick(&["-size", "100x80", grad, &rgba.to_string_lossy()]);
    (png16, rgba)
}

fn assert_16bit_pixel_and_alpha(path: &Path) {
    let p = path.to_string_lossy();
    let info = magick(&["identify", "-format", "%z %[channels]", &p]);
    assert!(
        info.starts_with("16 ") && info.contains("a"),
        "16-bit + alpha ({p}): {info}"
    );
    let fmt =
        "%[fx:round(p{50,40}.r*65535)] %[fx:round(p{50,40}.g*65535)] %[fx:round(p{50,40}.b*65535)]";
    assert_eq!(
        magick(&[&p, "-format", fmt, "info:"]).trim(),
        "12345 23456 34567"
    );
}

fn assert_unsigned_miff(path: &Path) {
    let raw = std::fs::read(path).expect("read miff");
    let head = String::from_utf8_lossy(&raw[..raw.len().min(1024)]);
    assert!(
        !head.contains("quantum:format=floating-point"),
        "MIFF must be unsigned: {path:?}"
    );
}

fn assert_unsigned_define_before_output(argv: &[String], label: &str) {
    let pos = argv
        .windows(2)
        .position(|w| w == ["-define", "quantum:format=unsigned"])
        .unwrap_or_else(|| panic!("{label}: missing -define quantum:format=unsigned in {argv:?}"));
    assert!(
        pos + 1 < argv.len() - 1,
        "{label}: define must precede output path"
    );
}

#[test]
fn grid_join_uses_uncompressed_intermediate_not_png() {
    let inputs = [PathBuf::from("/work/a.miff"), PathBuf::from("/work/b.miff")];
    let settings = Settings {
        layout: Layout::Grid,
        spacing: Spacing::Small,
        background: Background::White,
        columns: 2,
    };
    let commands = join_commands(
        &inputs,
        Path::new("/work/output.jpg"),
        (800, 600),
        &settings,
    );
    assert_eq!(commands.len(), 2);
    let inter = commands[0].last().expect("intermediate output path");
    assert!(
        inter.ends_with(".grid.miff"),
        "expected .grid.miff: {inter}"
    );
    assert_unsigned_define_before_output(&commands[0], "grid MIFF");
    assert!(
        !commands[1]
            .windows(2)
            .any(|w| w == ["-define", "quantum:format=unsigned"]),
        "non-MIFF final step should not emit quantum:format=unsigned"
    );
}

#[test]
fn identify_probe_uses_ping_without_decoding_pixels() {
    let argv = identify_argv(&[PathBuf::from("/work/in.jpg")]);
    assert!(
        argv.iter().any(|arg| arg == "-ping"),
        "missing -ping: {argv:?}"
    );
}

#[test]
fn only_proven_formats_trust_the_ping_size() {
    let path = Path::new("/nonexistent");
    for format in ["JPEG", "PNG", "GIF", "BMP3", "TIFF", "HEIC", "AVIF", "WEBP"] {
        assert!(probe::ping_is_exact(format, "Undefined", path), "{format}");
    }
    for format in ["DNG", "CR3", "JXL", "JP2", "SVG"] {
        assert!(!probe::ping_is_exact(format, "Undefined", path), "{format}");
    }
}

#[test]
fn stage_need_counts_uncompressed_miff_and_grid_intermediate() {
    let dir = TestDir::new("combine-need-math");
    let jpg = dir.file("a.jpg", &"x".repeat(3_000_000));
    let bmp = dir.file("b.bmp", &"x".repeat(3_000_000));
    let row = Settings {
        layout: Layout::Row,
        spacing: Spacing::None,
        background: Background::White,
        columns: 2,
    };
    let grid = Settings {
        layout: Layout::Grid,
        spacing: Spacing::Small,
        ..row
    };
    let need_jpg_row = probe::initial_work_need(&[jpg.clone(), jpg.clone()], &row, &AtomicBool::new(false));
    assert!(need_jpg_row >= 6_000_000 * 12);
    assert!(probe::initial_work_need(&[jpg.clone(), jpg], &grid, &AtomicBool::new(false)) > need_jpg_row);
    assert!(probe::initial_work_need(&[bmp.clone(), bmp], &row, &AtomicBool::new(false)) < need_jpg_row);
}

#[test]
fn scale_step_argv_preserves_16_bit_and_normalizes_8_bit_miff() {
    let settings = Settings {
        layout: Layout::Row,
        spacing: Spacing::None,
        background: Background::White,
        columns: 2,
    };
    let out = Path::new("/w/scaled-0.miff");
    let a8 = probe::scale_step_argv(Path::new("/w/in.jpg"), out, (800, 600), &settings, true, 8);
    assert!(a8.windows(2).any(|w| w == ["-colorspace", "sRGB"]));
    assert!(a8.windows(2).any(|w| w == ["+set", "jpeg:sampling-factor"]));
    assert!(a8.windows(2).any(|w| w == ["-depth", "8"]));
    assert_unsigned_define_before_output(&a8, "8-bit scale MIFF");
    assert_eq!(a8.last().map(String::as_str), Some("/w/scaled-0.miff"));
    let a16 = probe::scale_step_argv(Path::new("/w/in.png"), out, (800, 600), &settings, true, 16);
    assert_unsigned_define_before_output(&a16, "16-bit scale MIFF");
    assert_eq!(a16.last().map(String::as_str), Some("/w/scaled-0.miff"));
    assert!(!a16.contains(&"-depth".to_string()));
}

#[test]
fn webp_exif_probe_uses_open_regular_and_checks_vp8x_flag() {
    let dir = TestDir::new("combine-webp-exif");
    let make_vp8x = |name: &str, flags: u8| {
        let mut bytes = [0u8; 24];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"WEBP");
        bytes[12..16].copy_from_slice(b"VP8X");
        bytes[20] = flags;
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("write webp");
        path
    };
    let with_exif = make_vp8x("exif.webp", 0x08);
    let no_exif = make_vp8x("plain.webp", 0x00);
    let short = dir.file("short.webp", "RIFF");
    assert!(!probe::ping_is_exact("WEBP", "Undefined", &with_exif));
    assert!(probe::ping_is_exact("WEBP", "RightTop", &with_exif));
    assert!(probe::ping_is_exact("WEBP", "Undefined", &no_exif));
    assert!(probe::ping_is_exact("WEBP", "Undefined", &short));
    assert!(probe::ping_is_exact(
        "WEBP",
        "Undefined",
        &dir.join("missing.webp")
    ));
    let fifo = dir.join("pipe.webp");
    mkfifo(&fifo);
    assert!(
        within("webp_exif_fifo", move || probe::ping_is_exact(
            "WEBP",
            "Undefined",
            &fifo
        )),
        "open_regular must refuse a FIFO without blocking"
    );
}

#[test]
fn network_mount_stages_locally_when_room_exists_and_falls_back_when_tight() {
    let drive = TestDir::new("combine-net-drive");
    let local = TestDir::new("combine-net-local");
    test_local_roots(Some(vec![local.path().to_path_buf()]));
    test_force_network_mount(Some(drive.path()));

    let work =
        work_local_if_remote(drive.path(), "combine", "combine", "out.jpg", || 1024).unwrap();
    assert_eq!(test_take_last().as_deref(), Some(local.path()));
    drop(work);

    // Local space too small: fall back beside the sources instead of refusing.
    let work =
        work_local_if_remote(drive.path(), "combine", "combine", "out.jpg", || u64::MAX).unwrap();
    assert_eq!(test_take_last().as_deref(), Some(drive.path()));
    drop(work);
    test_force_network_mount(None);

    // Copy-fallback mounts (stages_off) keep main's refusal when local space is short.
    test_force_off_mount(Some(drive.path()));
    let err = work_local_if_remote(drive.path(), "combine", "combine", "out.jpg", || u64::MAX)
        .err()
        .expect("stages_off mounts must refuse when no local root can hold the stage");
    assert!(err.msg.contains("free on this computer"), "{}", err.msg);
    test_force_off_mount(None);
    test_local_roots(None);
}

#[test]
fn scale_and_grid_miff_steps_preserve_16bit_pixels() {
    if !has_tool("magick", "-version") {
        return;
    }
    let dir = TestDir::new("combine-miff-16bit");
    let (png16, rgba) = make_16bit_pair(&dir);
    let row_s = Settings {
        layout: Layout::Row,
        spacing: Spacing::Small,
        background: Background::Transparent,
        columns: 2,
    };
    let (r0, r1) = (dir.join("row-0.miff"), dir.join("row-1.miff"));
    run_cmd(&probe::scale_step_argv(
        &png16,
        &r0,
        (100, 80),
        &row_s,
        true,
        16,
    ));
    run_cmd(&probe::scale_step_argv(
        &rgba,
        &r1,
        (100, 80),
        &row_s,
        false,
        16,
    ));
    assert_unsigned_miff(&r0);
    let row_out = dir.join("deep_row.png");
    for cmd in join_commands(&[r0, r1], &row_out, (100, 80), &row_s) {
        run_cmd(&cmd);
    }
    assert_16bit_pixel_and_alpha(&row_out);

    if has_tool("montage", "-version") {
        let gs = Settings {
            layout: Layout::Grid,
            ..row_s
        };
        let (s0, s1) = (dir.join("grid-0.miff"), dir.join("grid-1.miff"));
        run_cmd(&probe::scale_step_argv(
            &png16,
            &s0,
            (100, 80),
            &gs,
            true,
            16,
        ));
        run_cmd(&probe::scale_step_argv(
            &rgba,
            &s1,
            (100, 80),
            &gs,
            false,
            16,
        ));
        assert_unsigned_miff(&s0);
        let grid_out = dir.join("deep_grid.png");
        let cmds = join_commands(&[s0, s1], &grid_out, (100, 80), &gs);
        run_cmd(&cmds[0]);
        assert_unsigned_miff(&dir.join("deep_grid.png.grid.miff"));
        run_cmd(&cmds[1]);
        assert_16bit_pixel_and_alpha(&grid_out);
    }
}

#[test]
fn combine_real_miff_preserves_cmyk_16bit_alpha_and_leaves_no_stage() {
    if crate::backend::sandboxprobe::skipped() || !has_tool("magick", "-version") {
        return;
    }
    let drive = TestDir::new("combine-fidelity-drive");
    let local = TestDir::new("combine-fidelity-local");
    let (cmyk, srgb) = (drive.join("red_cmyk.jpg"), drive.join("blue_srgb.jpg"));
    magick(&[
        "-size",
        "100x80",
        "xc:red",
        "-colorspace",
        "CMYK",
        &cmyk.to_string_lossy(),
    ]);
    magick(&["-size", "100x80", "xc:blue", &srgb.to_string_lossy()]);
    let (png16, rgba) = make_16bit_pair(&drive);

    let (mime, aliases) = (
        crate::backend::mime::Db::load(),
        crate::backend::aliases::Aliases::load(),
    );
    let (tx, _rx) = std::sync::mpsc::channel();
    let run_one = |paths: Vec<PathBuf>, format: &str, name: &str, layout: &str, bg: &str| {
        let ask = Ask {
            request_id: 1,
            menu_id: 0,
            paths,
            format: format.into(),
            name: name.into(),
            layout: layout.into(),
            spacing: "Small".into(),
            background: bg.into(),
            columns: 2,
        };
        let sources = printtool::Sources {
            selection: Ok(None),
            mime: &mime,
            aliases: &aliases,
        };
        run(ask, sources, 1, Arc::new(AtomicBool::new(false)), &tx)
    };

    test_force_off_mount(Some(drive.path()));
    test_local_roots(Some(vec![local.path().to_path_buf()]));
    let reply = run_one(vec![cmyk, srgb], "png", "cmyk_mix.png", "Row", "White");
    test_local_roots(None);
    test_force_off_mount(None);
    assert!(crate::json::field_bool(&reply, "ok"), "{reply}");
    let px = magick(&[
        &drive.join("cmyk_mix.png").to_string_lossy(),
        "-format",
        "%[pixel:p{30,40}]",
        "info:",
    ]);
    assert!(
        px.contains("255,0,0") || px.contains("red"),
        "CMYK red must stay red: {px}"
    );

    let reply = run_one(
        vec![png16, rgba],
        "png",
        "deep_col.png",
        "Column",
        "Transparent",
    );
    assert!(crate::json::field_bool(&reply, "ok"), "{reply}");
    assert_16bit_pixel_and_alpha(&drive.join("deep_col.png"));
    for dir_path in [drive.path(), local.path()] {
        let has_stage = std::fs::read_dir(dir_path)
            .expect("read_dir")
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().starts_with(".flea-work-"));
        assert!(!has_stage, "leftover stage in {dir_path:?}");
    }
}
