use super::*;

#[test]
fn times_map_onto_instants() {
    let t = Time(1_000_001);
    let epoch = Instant::now();
    let at = epoch + Duration::from_micros(t.0 - 1);
    assert_eq!(at.duration_since(epoch), Duration::from_secs(1));
}
