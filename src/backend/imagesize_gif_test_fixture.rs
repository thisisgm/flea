// A GIF of `n` frames: header, four-colour global palette, then one control extension and image block per frame.
pub(crate) fn gif_of(n: usize) -> Vec<u8> {
    let mut g = b"GIF89a".to_vec();
    g.extend_from_slice(&[4, 0, 4, 0, 0x81, 0, 0]);
    g.extend_from_slice(&[0u8; 12]);
    for _ in 0..n {
        g.extend_from_slice(&[0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
        g.extend_from_slice(&[0x2C, 0, 0, 0, 0, 4, 0, 4, 0, 0, 2, 3, 1, 2, 3, 0]);
    }
    g.push(0x3B);
    g
}

// Runs one call and answers its result with the bytes this thread read from files meanwhile.
// Sample input: "rchar: 2837" among the "name: count" rows of /proc/thread-self/io.
pub(crate) fn bytes_read<T>(call: impl FnOnce() -> T) -> (T, u64) {
    let sample = || {
        let io = std::fs::read_to_string("/proc/thread-self/io").expect("per-thread io counters");
        let count = io
            .lines()
            .find_map(|l| l.strip_prefix("rchar: "))
            .expect("rchar line");
        (
            count.trim().parse::<u64>().expect("a count"),
            io.len() as u64,
        )
    };
    let (before, own) = sample();
    let out = call();
    // The first sample's own read lands in the second count.
    (out, sample().0 - before - own)
}
