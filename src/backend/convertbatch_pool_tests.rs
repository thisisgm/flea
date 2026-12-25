use super::*;
use crate::backend::testdir::TestDir;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Barrier,
};
use std::time::{Duration, Instant};

#[test]
fn pool_overlaps_items_by_counting_and_preserves_order() {
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let barrier = Barrier::new(4);
    let cancel = AtomicBool::new(false);
    let out = run_all(8, 4, &cancel, |i, _| {
        let now = active.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        if i < 4 {
            barrier.wait();
        }
        active.fetch_sub(1, Ordering::SeqCst);
        Ok(i * 10)
    })
    .unwrap();
    assert_eq!(
        peak.load(Ordering::SeqCst),
        4,
        "four workers must run concurrently"
    );
    assert_eq!(out, [0, 10, 20, 30, 40, 50, 60, 70]);
}

#[test]
fn pool_reports_first_failure_in_selection_order_and_stops_later_items() {
    let entered = Barrier::new(4);
    let saw_stop = AtomicBool::new(false);
    let started_past_fail = AtomicBool::new(false);
    let cancel = AtomicBool::new(false);
    let err = run_all(6, 4, &cancel, |i, stop| {
        if i < 4 {
            entered.wait();
        } else {
            started_past_fail.store(true, Ordering::SeqCst);
        }
        match i {
            0 => {
                // Wait until item 2 has failed and item 3 observed stop(), so selection order beats time order.
                while !saw_stop.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                assert!(!stop(), "items before a later failure must not be stopped");
                Err("item 0 failed".into())
            }
            1 => {
                // Free this worker only after the failure is known, or it may rightly take item 4.
                while !saw_stop.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                Ok(1)
            }
            2 => Err("item 2 failed".into()),
            3 => {
                while !stop() {
                    std::thread::yield_now();
                }
                saw_stop.store(true, Ordering::Release);
                Err("cancelled".into())
            }
            _ => Ok(i),
        }
    })
    .unwrap_err();
    assert_eq!(err, "item 0 failed");
    assert!(
        saw_stop.load(Ordering::SeqCst),
        "items after a failure observe stop()"
    );
    assert!(
        !started_past_fail.load(Ordering::SeqCst),
        "items queued past a failure never start"
    );
}

#[test]
fn pool_cancel_stops_every_running_worker() {
    let entered = Barrier::new(3);
    let stopped = AtomicUsize::new(0);
    let cancel = AtomicBool::new(false);
    let err = std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            run_all(6, 2, &cancel, |i, stop| {
                if i < 2 {
                    entered.wait();
                }
                while !stop() {
                    std::thread::yield_now();
                }
                stopped.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>("cancelled".into())
            })
        });
        entered.wait();
        cancel.store(true, Ordering::SeqCst);
        handle.join().unwrap().unwrap_err()
    });
    assert_eq!(err, "cancelled");
    assert_eq!(stopped.load(Ordering::SeqCst), 2);
}

#[test]
fn worker_limit_respects_cores_cap_memory_and_single_huge_image() {
    let gib = 1024 * 1024 * 1024u64;
    let mib = 1024 * 1024u64;
    let mp12 = 12_000_000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let mp50 = 50_000_000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let mp100 = 100_000_000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    assert_eq!(worker_limit(16 * gib, mp12, 16), 8, "never more than 8");
    assert_eq!(worker_limit(16 * gib, mp12, 4), 4, "never more than cores");
    assert_eq!(worker_limit(16 * gib, mp12, 1), 1);
    assert_eq!(
        worker_limit(6 * gib, mp50, 8),
        3,
        "8 GB box bounds 50 MP jobs"
    );
    assert_eq!(
        worker_limit(2560 * mib, mp50, 4),
        1,
        "4 GB box runs 50 MP one at a time"
    );
    assert_eq!(
        worker_limit(2560 * mib, mp100, 8),
        1,
        "single 100 MP image still runs"
    );
    assert_eq!(worker_limit(0, mp100, 0), 1, "zero inputs stay safe at 1");
}

#[test]
fn meminfo_and_cgroup_parsers_read_limits() {
    let sample =
        "MemTotal:       16400120 kB\nMemFree:         1000000 kB\nMemAvailable:    8388608 kB\n";
    assert_eq!(
        parse_meminfo_available(sample),
        Some(8 * 1024 * 1024 * 1024)
    );
    let d = TestDir::new("convert-pool-cgroup");
    let leaf = d.dir("user.slice/app.slice");
    std::fs::write(d.join("user.slice/memory.max"), "4294967296\n").unwrap();
    std::fs::write(d.join("user.slice/memory.current"), "1073741824\n").unwrap();
    std::fs::write(leaf.join("memory.max"), "max\n").unwrap();
    let got = cgroup_available_bytes("0::/user.slice/app.slice\n", d.path());
    assert_eq!(got, Some(3 * 1024 * 1024 * 1024));
}

#[test]
fn progress_never_regresses_under_concurrent_steps() {
    let (tx, rx) = std::sync::mpsc::channel();
    let prog = Progress::new(&tx, 1, 7, 16);
    prog.start(Path::new("/a/0.png"));
    let cancel = AtomicBool::new(false);
    run_all(16, 4, &cancel, |i, _| {
        prog.step(Path::new(&format!("/a/{i}.png")));
        Ok(())
    })
    .unwrap();
    drop(tx);
    let values: Vec<usize> = rx
        .iter()
        .map(|msg| match msg {
            OpMsg::Meta { line } => crate::json::field_usize(&line, "done").unwrap(),
            _ => panic!("unexpected op msg"),
        })
        .collect();
    assert_eq!(values.first(), Some(&0));
    assert_eq!(values.last(), Some(&CONVERSION_PROGRESS));
    assert!(
        values.windows(2).all(|pair| pair[0] <= pair[1]),
        "{values:?}"
    );
}

#[test]
fn cpu_activity_extends_silence_wait_while_hung_tool_still_times_out() {
    let d = TestDir::new("printtool-silence");
    let busy = d.script(
        "busy",
        "#!/bin/sh\nend=$(($(date +%s) + 1))\ni=0\nwhile [ \"$(date +%s)\" -lt \"$end\" ]; do i=$((i + 1)); done\nprintf ok\n",
    );
    let active_out = crate::backend::printtool::run_with(
        &[busy.to_string_lossy().into_owned()],
        &|| false,
        Duration::from_millis(250),
        true,
    );
    assert_eq!(active_out.unwrap(), "ok");

    let hung = d.script("hung", "#!/bin/sh\nsleep 30\n");
    let start = Instant::now();
    let err = crate::backend::printtool::run_with(
        &[hung.to_string_lossy().into_owned()],
        &|| false,
        Duration::from_millis(120),
        true,
    )
    .unwrap_err();
    assert!(err.message.contains("took longer"), "{}", err.message);
    assert!(start.elapsed() < Duration::from_secs(4));
}

fn put(dir: &TestDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn synth_jpeg(w: u16, h: u16) -> Vec<u8> {
    let [hb, hl] = h.to_be_bytes();
    let [wb, wl] = w.to_be_bytes();
    vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, hb, hl, wb, wl, 1, 1, 0x11, 0, 0xFF, 0xD9,
    ]
}

fn synth_png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR".to_vec();
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    b
}

fn synth_bmp(w: i32, h: i32) -> Vec<u8> {
    let mut b = vec![0u8; 26];
    b[0..2].copy_from_slice(b"BM");
    b[18..22].copy_from_slice(&w.to_le_bytes());
    b[22..26].copy_from_slice(&h.to_le_bytes());
    b
}

fn synth_webp_vp8x(w: u32, h: u32, flags: u8) -> Vec<u8> {
    let (wm, hm) = (w - 1, h - 1);
    let mut b = b"RIFF\x16\0\0\0WEBPVP8X\x0A\0\0\0".to_vec();
    b.extend_from_slice(&[flags, 0, 0, 0, wm as u8, (wm >> 8) as u8, (wm >> 16) as u8]);
    b.extend_from_slice(&[hm as u8, (hm >> 8) as u8, (hm >> 16) as u8]);
    b
}

fn synth_webp_vp8(w: u16, h: u16) -> Vec<u8> {
    let mut b = vec![0u8; 30];
    b[0..16].copy_from_slice(b"RIFF\x16\0\0\0WEBPVP8 ");
    b[26..28].copy_from_slice(&(w & 0x3FFF).to_le_bytes());
    b[28..30].copy_from_slice(&(h & 0x3FFF).to_le_bytes());
    b
}

fn synth_tiff(little: bool, w: u32, h: u32, next_ifd: Option<u32>) -> Vec<u8> {
    let w16 = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let w32 = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let mut b = if little {
        b"II".to_vec()
    } else {
        b"MM".to_vec()
    };
    b.extend_from_slice(&w16(42));
    b.extend_from_slice(&w32(8));
    b.extend_from_slice(&w16(2));
    for (tag, val) in [(256u16, w), (257u16, h)] {
        b.extend_from_slice(&w16(tag));
        b.extend_from_slice(&w16(4));
        b.extend_from_slice(&w32(1));
        b.extend_from_slice(&w32(val));
    }
    if let Some(next) = next_ifd {
        b.extend_from_slice(&w32(next));
    }
    b
}

fn synth_gif(w: u16, h: u16, frames: usize) -> Vec<u8> {
    let mut b = b"GIF89a".to_vec();
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0]);
    for _ in 0..frames {
        b.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 1, 0, 0]);
    }
    b.push(0x3B);
    b
}

fn synth_ico(count: u16) -> Vec<u8> {
    let mut b = vec![0, 0, 1, 0];
    b.extend_from_slice(&count.to_le_bytes());
    let off = (6u32 + u32::from(count) * 16).to_le_bytes();
    for _ in 0..count {
        b.extend_from_slice(&[64, 64, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0]);
        b.extend_from_slice(&off);
    }
    b.extend_from_slice(&[0; 4]);
    b
}

#[test]
fn multipage_and_unknown_frame_images_use_full_jail_cap() {
    let d = TestDir::new("convert-pool-multipage");
    let gib = 1024 * 1024 * 1024u64;
    let a4_single = 2480u64 * 3508 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;

    let mut long_gif = synth_gif(640, 480, 1);
    long_gif.pop();
    long_gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 4, 0, 4, 0, 0, 2]);
    for _ in 0..(16 * 1024 * 1024 / 256 + 2) {
        long_gif.push(255);
        long_gif.extend_from_slice(&[0u8; 255]);
    }
    long_gif.extend_from_slice(&[0, 0x3B]);

    let cases = [
        put(
            &d,
            "scan-le.tiff",
            &synth_tiff(true, 2480, 3508, Some(4096)),
        ),
        put(
            &d,
            "scan-be.tif",
            &synth_tiff(false, 2480, 3508, Some(4096)),
        ),
        put(&d, "trunc.tiff", &synth_tiff(true, 2480, 3508, None)),
        put(&d, "anim.webp", &synth_webp_vp8x(2480, 3508, 0x02)),
        put(&d, "multi.ico", &synth_ico(2)),
        put(&d, "trunc.gif", &synth_gif(1000, 1000, 1)[..16]),
        put(&d, "long.gif", &long_gif),
    ];
    for path in &cases {
        let est = image_bytes(path);
        assert_eq!(est, sandbox::ADDRESS_SPACE_BYTES, "{}", path.display());
        assert_ne!(est, a4_single, "{}", path.display());
        assert_eq!(worker_limit(8 * gib, est, 8), 2, "{}", path.display());
    }
    let four = put(&d, "four.gif", &synth_gif(1000, 1000, 4));
    assert_eq!(
        image_bytes(&four),
        4 * 1_000_000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES
    );
}

#[test]
fn single_frame_formats_keep_parallel_worker_scaling() {
    let d = TestDir::new("convert-pool-single");
    let gib = 1024 * 1024 * 1024u64;
    let mp12 = 4000u64 * 3000 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;
    let a4 = 2480u64 * 3508 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES;

    let singles = [
        put(&d, "photo.jpg", &synth_jpeg(4000, 3000)),
        put(&d, "shot.png", &synth_png(4000, 3000)),
        put(&d, "bitmap.bmp", &synth_bmp(4000, 3000)),
        put(&d, "still.webp", &synth_webp_vp8(4000, 3000)),
        put(&d, "alpha.webp", &synth_webp_vp8x(4000, 3000, 0x10)),
    ];
    for path in &singles {
        let est = image_bytes(path);
        assert_eq!(est, mp12, "{}", path.display());
        assert_eq!(worker_limit(8 * gib, est, 8), 8, "{}", path.display());
    }
    let tiff_one = put(&d, "one.tiff", &synth_tiff(true, 2480, 3508, Some(0)));
    assert_eq!(image_bytes(&tiff_one), a4);
    assert_eq!(worker_limit(8 * gib, image_bytes(&tiff_one), 8), 8);
    let ico_one = put(&d, "one.ico", &synth_ico(1));
    assert_eq!(
        image_bytes(&ico_one),
        64 * 64 * BYTES_PER_PIXEL + BASE_IMAGE_BYTES
    );
}
