//! Issue #421: opt-in storage usage bars on mounted drives only, with 0 Hz idle wakeups.
use super::*;
use crate::g2::rail_places::rows::{LaidRow, UsageTone};
use flea::drive_usage::ProbeOutcome;
use flea::ui_logic_device_rail::usage::DriveUsage;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

const DRIVES: &str = r#"{"blockdevices":[
{"name":"nvme1n1","path":"/dev/nvme1n1","type":"disk","size":512110190592,"children":[{"name":"nvme1n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}]},
{"name":"sda","path":"/dev/sda","type":"disk","tran":"usb","rm":true,"model":"USB Flash Disk","size":124623257600,"children":[
{"name":"sda1","path":"/dev/sda1","type":"part","label":"128GB","mountpoints":["/run/media/gm/128GB"],"fstype":"vfat","rm":true,"size":124622209024}]},
{"name":"sdb","path":"/dev/sdb","type":"disk","tran":"usb","rm":false,"model":"Spare Disk","size":256060514304,"children":[
{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"Backup","mountpoints":[null],"fstype":"ext4","size":253910581248}]},
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","tran":"nvme","rm":false,"model":"KBG40ZNS256G NVMe KIOXIA 256GB","size":256060514304,"children":[
{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","fstype":"crypto_LUKS","mountpoints":[null],"size":253910581248}]}
]}"#;

const STICK: &str = "128GB";
const BACKUP: &str = "Backup";
const LOCKED: &str = "KBG40ZNS256G NVMe KIOXIA 256GB";

type ProbeBatches = Arc<Mutex<Vec<Vec<String>>>>;

fn install_usage_reader(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Arc<AtomicUsize>, ProbeBatches) {
    let calls = Arc::new(AtomicUsize::new(0));
    let batches = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let calls_ref = Arc::clone(&calls);
    let batches_ref = Arc::clone(&batches);
    let devices = shell.read_with(cx, |shell, _| shell.rail.as_ref().unwrap().devices.clone());
    devices.update(cx, |source, _| {
        source.set_usage_reader(Arc::new(move |paths: &[String]| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            batches_ref.lock().unwrap().push(paths.to_vec());
            paths
                .iter()
                .map(|path| match path.as_str() {
                    "/" => (
                        path.clone(),
                        ProbeOutcome::Usage(DriveUsage::from_percent(64)),
                    ),
                    "/run/media/gm/128GB" => (
                        path.clone(),
                        ProbeOutcome::Usage(DriveUsage::from_percent(92)),
                    ),
                    _ => (path.clone(), ProbeOutcome::Unavailable),
                })
                .collect()
        }));
    });
    (calls, batches)
}

fn device_rows(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> (Vec<LaidRow>, f32, Option<crate::list::Palette>) {
    let producer = producer(shell, cx);
    producer.read_with(cx, |producer, _| {
        let laid = producer.laid.borrow();
        let rows = laid
            .rows
            .iter()
            .filter(|row| ["minipc", STICK, BACKUP, LOCKED].contains(&row.label.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        (rows, laid.row_gap, laid.palette)
    })
}

fn named<'a>(rows: &'a [LaidRow], label: &str) -> &'a LaidRow {
    rows.iter().find(|row| row.label == label).unwrap()
}

#[gpui::test]
fn drive_usage_off_by_default_runs_zero_probes_and_keeps_compact_rows(cx: &mut TestAppContext) {
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false}"#;
    let (shell, _service, mut cx) = root_with(cx, places, DRIVES);
    let (calls, _) = install_usage_reader(&shell, &mut cx);
    frame(&mut cx);
    cx.run_until_parked();
    let (rows, _, _) = device_rows(&shell, &mut cx);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "disabled setting runs zero usage probes"
    );
    for row in &rows {
        assert_eq!(row.rect.height, 29., "{} keeps compact height", row.label);
        assert!(row.usage.is_none(), "{} draws no usage bar", row.label);
        assert!(row.detail.is_empty(), "{} draws no percentage", row.label);
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn drive_usage_enables_bars_on_mounted_drives_only_with_zero_idle_wakeups(cx: &mut TestAppContext) {
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false,"driveUsage":false}"#;
    let (shell, _service, mut cx) = root_with(cx, places, DRIVES);
    let (calls, batches) = install_usage_reader(&shell, &mut cx);
    frame(&mut cx);
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Enabling Settings > Places > Show drive usage triggers exactly one off-thread batch.
    let enabled = flea::jsondoc::parse(
        r#"{"places":{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false,"driveUsage":true}}"#,
    )
    .unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&enabled, cx));
    cx.run_until_parked();
    frame(&mut cx);

    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "enabling probes mounted drives once"
    );
    let probed = batches.lock().unwrap().first().cloned().unwrap_or_default();
    assert_eq!(
        probed,
        vec!["/".to_string(), "/run/media/gm/128GB".to_string()],
        "only mounted drives are probed"
    );

    // 0 Hz idle wakeup guarantee: advancing the clock without device events runs zero extra probes.
    cx.advance_clock(Duration::from_secs(60));
    frame(&mut cx);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "60s idle window runs zero usage probes"
    );

    let (quads, scale) = cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        (window.painted_quads(), window.scale_factor())
    });
    let (rows, gap, palette) = device_rows(&shell, &mut cx);
    let palette = palette.expect("painted rail records theme palette");
    let root_row = named(&rows, "minipc");
    let stick_row = named(&rows, STICK);
    let backup_row = named(&rows, BACKUP);
    let locked_row = named(&rows, LOCKED);

    // Unmounted and locked drives keep their exact compact height and draw no usage bar.
    assert_eq!(backup_row.rect.height, 29.);
    assert!(backup_row.usage.is_none());
    assert!(backup_row.detail.is_empty());
    assert_eq!(locked_row.rect.height, 29.);
    assert!(locked_row.usage.is_none());
    assert!(locked_row.detail.is_empty());

    // Mounted drives expand cleanly for the bar and align muted percentages on the trailing edge.
    let root_usage = root_row.usage.as_ref().expect("root drive draws usage bar");
    let stick_usage = stick_row
        .usage
        .as_ref()
        .expect("mounted stick draws usage bar");
    assert_eq!(root_row.detail, "64%");
    assert_eq!(stick_row.detail, "92%");
    assert_eq!(root_usage.percent, 64);
    assert_eq!(stick_usage.percent, 92);
    assert_eq!(root_usage.tone, UsageTone::Accent);
    assert_eq!(stick_usage.tone, UsageTone::Warning);
    assert!(root_row.rect.height > 29.);
    assert_eq!(root_usage.bar_rect.height, 3.);
    assert_eq!(root_usage.bar_rect.x, root_row.label_rect.x);
    assert_eq!(root_usage.bar_rect.width, root_row.label_rect.width);
    assert!(root_usage.bar_rect.y > root_row.label_rect.y + root_row.label_rect.height);

    // Muted percentages align on one right edge before the trailing slot.
    let slot = stick_row.indicator_rect;
    let edge = slot.x - gap;
    assert!(((root_row.detail_rect.x + root_row.detail_rect.width) - edge).abs() < 0.01);
    assert!(((stick_row.detail_rect.x + stick_row.detail_rect.width) - edge).abs() < 0.01);

    // Verify painted fill quads carry theme accent (< 90%) and error_on_surface (>= 90%).
    let find_fill = |bar: crate::rail::geometry::Rect, expected: gpui::Hsla| {
        quads.iter().any(|quad| {
            let y = quad.bounds.origin.y.0 / scale;
            let h = quad.bounds.size.height.0 / scale;
            let x = quad.bounds.origin.x.0 / scale;
            (x - bar.x).abs() < 1.
                && (y - bar.y).abs() < 1.
                && (h - bar.height).abs() < 1.
                && quad.background.as_solid() == Some(expected)
        })
    };
    assert!(
        find_fill(
            root_usage.bar_rect,
            palette
                .foreground
                .opacity(crate::g2::rail_places::rows::usage::TRACK_ALPHA)
        ),
        "usage track paints with high-contrast foreground alpha"
    );
    assert!(
        find_fill(root_usage.bar_rect, palette.accent),
        "64% bar paints with accent"
    );
    assert!(
        find_fill(stick_usage.bar_rect, palette.error_on_surface),
        "92% bar paints with warning/danger surface role"
    );

    // Turning the setting back off hides bars immediately and triggers no further probes.
    let disabled = flea::jsondoc::parse(
        r#"{"places":{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false,"driveUsage":false}}"#,
    )
    .unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&disabled, cx));
    cx.run_until_parked();
    frame(&mut cx);
    let (rows_off, _, _) = device_rows(&shell, &mut cx);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "disabling does not probe");
    for row in &rows_off {
        assert_eq!(row.rect.height, 29.);
        assert!(row.usage.is_none());
        assert!(row.detail.is_empty());
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn drive_usage_and_drive_size_both_on_keep_size_and_percentage_aligned(cx: &mut TestAppContext) {
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":true,"driveUsage":false}"#;
    let (shell, _service, mut cx) = root_with(cx, places, DRIVES);
    let _ = install_usage_reader(&shell, &mut cx);
    let enabled = flea::jsondoc::parse(
        r#"{"places":{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":true,"driveUsage":true}}"#,
    )
    .unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&enabled, cx));
    cx.run_until_parked();
    frame(&mut cx);

    let (rows, gap, _) = device_rows(&shell, &mut cx);
    let root_row = named(&rows, "minipc");
    let stick_row = named(&rows, STICK);
    let locked_row = named(&rows, LOCKED);

    assert_eq!(root_row.detail, "512.1 GB");
    assert_eq!(stick_row.detail, "124.6 GB");
    assert_eq!(locked_row.detail, "253.9 GB");
    assert_eq!(
        locked_row.rect.height, 29.,
        "locked drive height stays unchanged"
    );

    let slot = stick_row.indicator_rect;
    let edge = slot.x - gap;
    for (row, expected_pct) in [(root_row, "64%"), (stick_row, "92%")] {
        let usage = row.usage.as_ref().expect("mounted drive carries usage");
        assert_eq!(usage.label, expected_pct);
        let pct_rect = usage
            .label_rect
            .expect("secondary percentage rect sits below drive size");
        assert!(
            ((pct_rect.x + pct_rect.width) - edge).abs() < 0.01,
            "{} secondary pct aligns on shared right edge",
            row.label
        );
        assert!(
            usage.bar_rect.x + usage.bar_rect.width <= pct_rect.x - gap + 0.01,
            "{} bar never overlaps secondary pct",
            row.label
        );
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn timed_out_refresh_preserves_cached_usage_for_still_mounted_drive(cx: &mut TestAppContext) {
    let places = r#"{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false,"driveUsage":false}"#;
    let (shell, service, mut cx) = root_with(cx, places, DRIVES);
    let devices = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().devices.clone());
    let mode = Arc::new(AtomicUsize::new(0));
    let mode_ref = Arc::clone(&mode);
    devices.update(&mut cx, |source, _| {
        source.set_usage_reader(Arc::new(move |paths: &[String]| {
            let phase = mode_ref.load(Ordering::SeqCst);
            paths
                .iter()
                .map(|path| match (path.as_str(), phase) {
                    ("/run/media/gm/128GB", 0) => (
                        path.clone(),
                        ProbeOutcome::Usage(DriveUsage::from_percent(50)),
                    ),
                    ("/run/media/gm/128GB", 1) => (path.clone(), ProbeOutcome::Pending),
                    ("/run/media/gm/128GB", _) => (path.clone(), ProbeOutcome::Unavailable),
                    ("/", _) => (
                        path.clone(),
                        ProbeOutcome::Usage(DriveUsage::from_percent(64)),
                    ),
                    _ => (path.clone(), ProbeOutcome::Unavailable),
                })
                .collect()
        }));
    });

    let enabled = flea::jsondoc::parse(
        r#"{"places":{"rail":"shown","sidebarWidth":192,"showUnmounted":true,"driveSize":false,"driveUsage":true}}"#,
    )
    .unwrap();
    shell.update(&mut cx, |shell, cx| shell.rail_state(&enabled, cx));
    cx.run_until_parked();
    frame(&mut cx);
    let (rows, _, _) = device_rows(&shell, &mut cx);
    let stick = named(&rows, STICK);
    assert_eq!(stick.detail, "50%");
    assert_eq!(stick.rect.height, 35.);

    // A timed-out or in-flight refresh keeps the cached 50% bar instead of blanking to 29 px.
    mode.store(1, Ordering::SeqCst);
    devices.update(&mut cx, |source, cx| source.poll_now(cx));
    service.answer("lsblk", 1, DRIVES);
    cx.run_until_parked();
    frame(&mut cx);
    let (rows_pending, _, _) = device_rows(&shell, &mut cx);
    let stick_pending = named(&rows_pending, STICK);
    assert_eq!(stick_pending.detail, "50%");
    assert_eq!(stick_pending.rect.height, 35.);
    assert!(stick_pending.usage.is_some());

    // An explicit Unavailable answer clears the cached bar cleanly.
    mode.store(2, Ordering::SeqCst);
    devices.update(&mut cx, |source, cx| source.poll_now(cx));
    service.answer("lsblk", 2, DRIVES);
    cx.run_until_parked();
    frame(&mut cx);
    let (rows_gone, _, _) = device_rows(&shell, &mut cx);
    let stick_gone = named(&rows_gone, STICK);
    assert_eq!(stick_gone.rect.height, 29.);
    assert!(stick_gone.usage.is_none());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn narrow_rail_with_drive_size_keeps_positive_bar_or_stays_compact(cx: &mut TestAppContext) {
    let places = r#"{"rail":"shown","sidebarWidth":160,"showUnmounted":true,"driveSize":true,"driveUsage":false}"#;
    let (shell, _service, mut cx) = root_with(cx, places, DRIVES);
    let _ = install_usage_reader(&shell, &mut cx);
    let enabled = flea::jsondoc::parse(
        r#"{"places":{"rail":"shown","sidebarWidth":160,"showUnmounted":true,"driveSize":true,"driveUsage":true}}"#,
    )
    .unwrap();
    shell.update(&mut cx, |shell, cx| {
        shell.launch.settings.data = flea::jsondoc::parse(
            r#"{"display":{"textSize":{"mode":20}},"places":{"rail":"shown","sidebarWidth":160,"showUnmounted":true,"driveSize":true,"driveUsage":true}}"#,
        )
        .unwrap();
        shell.rail_state(&enabled, cx);
    });
    cx.run_until_parked();
    frame(&mut cx);

    let (rows20, _, _) = device_rows(&shell, &mut cx);
    let locked20 = named(&rows20, LOCKED);
    for label in ["minipc", STICK] {
        let row = named(&rows20, label);
        if let Some(usage) = &row.usage {
            assert!(
                usage.bar_rect.width >= usage.bar_rect.height && usage.bar_rect.width > 0.,
                "{label} at text size 20 / 160 px rail draws a positive bar when expanded"
            );
        } else {
            assert_eq!(
                row.rect.height, locked20.rect.height,
                "{label} never grows for a 0 px bar"
            );
        }
    }

    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
