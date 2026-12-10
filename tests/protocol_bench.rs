//! Release-mode microbenchmark for protocol reply parsing (wall time + heap allocations).

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Atomic counters do not allocate or unwind. System owns all allocations,
// and the wrapper passes each operation through without changing its arguments.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: The caller supplies a nonzero-sized layout, forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The caller supplies a live allocation from this allocator (System)
        // and its original layout. Both are forwarded unchanged.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        // SAFETY: The caller supplies a live System allocation, its original layout,
        // and a nonzero size valid for that alignment. All are forwarded unchanged.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn reset_allocs() {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    ALLOC_BYTES.store(0, Ordering::SeqCst);
}

fn read_allocs() -> (usize, usize) {
    (
        ALLOC_COUNT.load(Ordering::SeqCst),
        ALLOC_BYTES.load(Ordering::SeqCst),
    )
}

fn build_rows_ascii() -> String {
    let mut s = String::with_capacity(56 * 1024);
    s.push_str(r#"{"t":"rows","start":0,"rows":["#);
    for i in 0..350usize {
        if i > 0 {
            s.push(',');
        }
        let dir = i % 15 == 0;
        let icon = if dir { "folder" } else { "text-plain" };
        let k = usize::from(!dir);
        let dev = if dir { r#","v":2049"# } else { "" };
        s.push_str(&format!(
            r#"{{"n":"file_{i:06}.txt","d":{dir},"s":{},"m":{},"b":1700000000,"p":{},"i":"{icon}","t":{},"k":{k},"source":"2049:{}:32768"{dev}}}"#,
            (i * 4096) + 128,
            1700000000i64 - (i as i64 * 7),
            if dir { 16877 } else { 33188 },
            !dir,
            200000 + i
        ));
    }
    s.push_str(r#"],"kinds":["Folder","Plain text document"],"ms":0.912,"listing":1}"#);
    s
}

fn build_rows_unicode() -> String {
    let mut s = String::with_capacity(64 * 1024);
    s.push_str(r#"{"t":"rows","start":350,"rows":["#);
    for i in 0..350usize {
        if i > 0 {
            s.push(',');
        }
        let dir = i % 12 == 0;
        let icon = if dir { "folder" } else { "image-png" };
        let k = usize::from(!dir);
        let extra = if i % 20 == 0 {
            r#","tg":["Red","Work"]"#
        } else if i % 17 == 0 {
            r#","l":"../caf\u00e9/\"link\".png""#
        } else {
            ""
        };
        s.push_str(&format!(
            r#"{{"n":"caf\u00e9_{i:04}_\ud83d\udcc1_\"note\".png","d":{dir},"s":{},"m":{},"b":1700000000,"p":{},"i":"{icon}","t":{},"k":{k},"source":"2049:{}:32768"{extra}}}"#,
            (i * 8192) + 512,
            1700000000i64 - (i as i64 * 13),
            if dir { 16877 } else { 33188 },
            !dir,
            300000 + i
        ));
    }
    s.push_str(
        r#"],"kinds":["Folder","PNG image"],"ms":1.104,"listing":2,"z":[[350,4096],[362,16384]]}"#,
    );
    s
}

fn bench_case(name: &str, line: &str, iters: usize, rounds: usize) {
    for _ in 0..20 {
        black_box(flea::protocol::parse_reply(black_box(line)).unwrap());
    }
    reset_allocs();
    let parsed = flea::protocol::parse_reply(black_box(line)).unwrap();
    let (allocs, bytes) = read_allocs();
    black_box(parsed);

    let mut samples_us = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let start = Instant::now();
        for _ in 0..iters {
            black_box(flea::protocol::parse_reply(black_box(line)).unwrap());
        }
        let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0 / (iters as f64);
        samples_us.push(elapsed_us);
    }
    samples_us.sort_by(|a, b| a.total_cmp(b));
    let median = samples_us[samples_us.len() / 2];
    let min = samples_us[0];
    let max = samples_us[samples_us.len() - 1];
    println!(
        "BENCH {name} bytes={} median_us={median:.3} min_us={min:.3} max_us={max:.3} allocs={allocs} alloc_bytes={bytes}",
        line.len()
    );
}

#[test]
#[ignore = "run in release mode with -- --ignored --nocapture"]
fn protocol_reply_parse_benchmark() {
    let rows_ascii = build_rows_ascii();
    let rows_unicode = build_rows_unicode();
    let listed_ascii = r#"{"t":"listed","n":100000,"read":18.420,"sort":2.110,"v":2049,"w":true,"path":"/srv/files/project/demo"}"#;
    let listed_unicode = r#"{"t":"listed","n":100000,"read":18.420,"sort":2.110,"v":2049,"w":false,"gen":4,"changed":12,"path":"/srv/files/caf\u00e9/\ud83d\udcc1 work"}"#;

    bench_case("rows_350_ascii", &rows_ascii, 200, 15);
    bench_case("rows_350_unicode", &rows_unicode, 200, 15);
    bench_case("listed_ascii", listed_ascii, 5000, 15);
    bench_case("listed_unicode_gen", listed_unicode, 5000, 15);
}
