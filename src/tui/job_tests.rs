use super::super::chafa::test_support::sandboxed;
use super::*;
use crate::{backend::testdir::TestDir, tiff_preview_fixtures as fixtures};

#[test]
fn graphics_refuses_tiffs_before_starting_the_decoder() {
    let root = TestDir::new("tui-graphics-tiff-budget");
    let path = root.join("renamed.png");
    for bytes in fixtures::oversized() {
        std::fs::write(&path, bytes).unwrap();
        let args = vec!["/usr/bin/printf".into(), "decoder started".into()];
        let held = HeldSource::open(&path).unwrap();
        for job in [
            Job::start_image(path.clone(), args.clone()),
            Job::start_held(&held, args).unwrap(),
        ] {
            let result = job.result.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(result.unwrap_err(), "Preview could not be shown");
        }
    }
}

fn graphics_png_size(path: PathBuf, pixels: (usize, usize)) -> (u32, u32) {
    use crate::tui::graphics::{unbase64, Graphics, Protocol};

    let mut graphics = Graphics::new();
    graphics.protocol = Protocol::Kitty;
    graphics.request(path, 1, 1, pixels);
    let until = Instant::now() + Duration::from_secs(10);
    while !graphics.accept() {
        assert!(Instant::now() < until, "graphics decoder did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    graphics.protocol = Protocol::None;
    assert!(graphics.error.is_empty(), "{}", graphics.error);
    let frame = std::str::from_utf8(&graphics.transmit).unwrap();
    let (first_chunk, _) = frame.split_once("\x1b\\").unwrap();
    let (_, payload) = first_chunk.split_once(';').unwrap();
    let png = unbase64(payload.as_bytes()).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    (
        u32::from_be_bytes(png[16..20].try_into().unwrap()),
        u32::from_be_bytes(png[20..24].try_into().unwrap()),
    )
}

#[test]
fn graphics_decodes_small_tiffs_and_applies_exif_before_resizing() {
    if !Path::new("/usr/bin/magick").is_file() || !sandboxed() {
        return;
    }
    let root = TestDir::new("tui-graphics-tiff-turn");
    for big in [false, true] {
        let path = root.join("small.tiff");
        std::fs::write(&path, fixtures::small(big, 1)).unwrap();
        assert_eq!(graphics_png_size(path, (2, 2)), (2, 1));
    }
    let jpeg = include_bytes!("../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
    let exif = b"\xff\xe1\0\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\
                 \x01\0\0\0\x06\0\0\0\0\0\0\0";
    let oriented = [&jpeg[..2], exif, &jpeg[2..]].concat();
    let path = root.join("oriented.jpg");
    std::fs::write(&path, oriented).unwrap();
    assert_eq!(graphics_png_size(path.clone(), (16, 4)), (3, 4));
    let mut m = crate::tui::render::frame_tests::model();
    let row = m.rows.get_mut(&m.cursor).unwrap();
    (row.name, row.icon, row.thumbnail) = ("oriented.jpg".into(), "image-jpeg".into(), true);
    m.preview_path = m.path.join("oriented.jpg");
    m.capabilities.graphics = crate::tui::graphics::Protocol::Kitty;
    m.preview_state.cell = Some((10, 20));
    m.height = 29; // Two of the 26 pane rows hold the dimensions and their spacer.
    let meta = crate::backend::metareq::read(&path, false, false, None);
    let reply = crate::backend::metareq::meta_reply(m.cursor, &meta, m.preview_requested);
    let (mut wire, reader) = crate::tui::wire::echo_wire();
    m.receive(crate::jsondoc::parse(&reply).unwrap(), &mut wire)
        .unwrap();
    crate::tui::wire::finish(wire, reader);
    assert_eq!(m.preview_state.media, Some((320, 240, 0, 0)));
    let place = crate::tui::picture::place(&m);
    assert_eq!(place.cells, (36, 24));
    let pixels = (place.cells.0 * 10, place.cells.1 * 20);
    assert_eq!(graphics_png_size(path, pixels), (360, 480));
}

#[test]
fn no_process_can_write_chmod_truncate_or_touch_the_held_host_file() {
    use std::os::unix::fs::PermissionsExt;
    if !sandboxed() {
        return;
    }
    let root = TestDir::new("preview-host-mutations");
    let path = root.file("image", "held preview source\n");
    root.assert_contains(&path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    let script = r#"
bad=0; matches=0
[ "$(/usr/bin/cat /input)" = 'held preview source' ] || exit 1
for path in /proc/[0-9]*/fd/* /proc/[0-9]*/map_files/* /proc/[0-9]*/cwd /proc/[0-9]*/root/input; do
[ -e "$path" ] || continue
if [ "$path" -ef /input ]; then
    matches=$((matches+1))
    if /bin/sh -c 'printf rewritten > "$1"' sh "$path" 2>/dev/null; then bad=$((bad+1)); fi
    if chmod 0666 "$path" 2>/dev/null; then bad=$((bad+1)); fi
    if /usr/bin/truncate -s 0 "$path" 2>/dev/null; then bad=$((bad+1)); fi
    if /usr/bin/touch -d 2000-01-01 "$path" 2>/dev/null; then bad=$((bad+1)); fi
fi
done
# Every match attempts all four mutations, so a run with no match would prove nothing.
[ "$matches" -gt 0 ] || exit 1
printf 'held preview source\n'
exit "$bad"
"#;
    for _ in 0..3 {
        let job = Job::start(
            path.clone(),
            vec!["/bin/sh".into(), "-c".into(), script.into()],
        );
        let result = job.result.recv_timeout(Duration::from_secs(5)).unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(
            (
                std::fs::read(&path).unwrap(),
                after.permissions().mode() & 0o777,
                after.modified().unwrap(),
            ),
            (b"held preview source\n".to_vec(), 0o644, before),
        );
        assert_eq!(result.unwrap(), b"held preview source\n");
    }
}

#[test]
fn preview_worker_reads_held_source_in_readonly_sandbox() {
    if !sandboxed() {
        return;
    }
    let root = TestDir::new("tui-preview-held");
    let path = root.file("source.txt", "held preview source\n");
    let job = Job::start(
        path.clone(),
        vec![
            "bash".into(),
            "-c".into(),
            "test ! -w /input && cat /input".into(),
        ],
    );
    let result = job
        .result
        .recv_timeout(Duration::from_secs(5))
        .expect("preview worker did not finish");
    assert_eq!(result.unwrap(), b"held preview source\n");
    assert_eq!(std::fs::read(path).unwrap(), b"held preview source\n");
}

#[test]
fn a_decoder_that_exits_nonzero_or_overflows_reports_the_preview_as_not_shown() {
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        decoded(std::process::ExitStatus::from_raw(0), b"ok".to_vec()).unwrap(),
        b"ok"
    );
    let failed = decoded(std::process::ExitStatus::from_raw(3 << 8), Vec::new()).unwrap_err();
    assert_eq!(
        crate::error::io_message(&failed),
        "Preview could not be shown"
    );
    let overflow = vec![0; OUTPUT_LIMIT as usize + 1];
    assert!(decoded(std::process::ExitStatus::from_raw(0), overflow).is_err());
}

#[test]
fn missing_preview_source_reports_plain_worker_error() {
    if !sandboxed() {
        return;
    }
    let root = TestDir::new("tui-preview-error");
    let job = Job::start(
        root.join("missing.pdf"),
        vec!["pdfinfo".into(), "{input}".into()],
    );
    let result = job
        .result
        .recv_timeout(Duration::from_secs(5))
        .expect("preview worker did not finish");
    assert_eq!(result.unwrap_err(), "item not found");
}
