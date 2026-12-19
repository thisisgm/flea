use super::*;

// spec: SEC-10
#[tokio::test(start_paused = true)]
async fn a_receiver_that_stops_reading_fails_the_upload() {
    // A pipe nobody reads: the write fills it, then waits.
    let (mut ours, _theirs) = tokio::io::duplex(1024);
    let started = Instant::now();
    let e = write(&mut ours, &[0; 4096]).await.unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut);
    assert_eq!(started.elapsed(), WRITE_TIMEOUT);
}

// spec: UP-1b, MDNS-5
#[test]
fn gzip_only_for_a_receiver_whose_flags_leave_out_dvzip() {
    assert_eq!(compressor(0x089), Compressor::Gzip);
    assert_eq!(compressor(0x08b), Compressor::DvZip);
    assert_eq!(compressor(0x3fb), Compressor::DvZip);
    // No TXT yet, or flags no valid receiver sends.
    assert_eq!(compressor(0), Compressor::DvZip);
    assert_eq!(compressor(0x001), Compressor::DvZip);
}
