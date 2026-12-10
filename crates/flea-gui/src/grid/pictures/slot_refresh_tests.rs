//! One-shot refresh recovery bounds: failed refresh stops in Slot::Failed without looping, and cacheOnly never asks to refresh.
use super::{
    slot_decode_tests::{deliver, open, pictures, settle_local, step, switch, thumbed, Sandbox},
    Slot,
};
use crate::window::startup::View;
use flea::jsondoc::{parse, Json};
use gpui::TestAppContext;
use std::{fs::File, io::BufWriter, time::Duration};

fn write_rgba(dir: &Sandbox, name: &str, rgba: &[u8]) -> String {
    let path = dir.0.join(name);
    let mut enc = png::Encoder::new(BufWriter::new(File::create(&path).unwrap()), 256, 256);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
    path.to_string_lossy().into_owned()
}

#[gpui::test]
fn failed_refresh_does_not_loop_and_cache_only_never_requests_refresh(cx: &mut TestAppContext) {
    let dir = Sandbox::new("refresh-bound");
    let raw = [80u8, 40, 160, 255].repeat(256 * 256);
    let big = write_rgba(&dir, "stay-bad.png", &raw);
    let (handle, mut lines) = open(cx, View::List);
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big));
    cx.run_until_parked();
    step(cx, handle);
    std::fs::write(&big, b"\x89PNG\r\n\x1a\ncorrupt").unwrap();
    switch(cx, handle, View::Grid);
    while lines().is_some() {}
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    step(cx, handle);
    let first: Vec<String> = std::iter::from_fn(&mut lines).collect();
    assert!(first
        .iter()
        .any(|l| l == r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#));

    // A second failure after refresh lands in Slot::Failed and must never re-ask.
    deliver(cx, handle, &thumbed(0, &big));
    cx.run_until_parked();
    step(cx, handle);
    assert!(handle
        .update(cx, |shell, _, _| {
            matches!(
                pictures(shell).map.borrow().slots.get(&0),
                Some(Slot::Failed { .. })
            )
        })
        .unwrap());
    while lines().is_some() {}
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    step(cx, handle);
    let second: Vec<String> = std::iter::from_fn(&mut lines).collect();
    assert!(second.iter().all(|l| !l.contains(r#""c":"thumb""#)));

    // Under an off storage class (cacheOnly:true), upgrade failure never sends refresh:true.
    let net_png = write_rgba(&dir, "net.png", &raw);
    let (net_handle, mut net_lines) = open(cx, View::List);
    step(cx, net_handle);
    while net_lines().is_some() {}
    deliver(
        cx,
        net_handle,
        r#"{"t":"fsinfo","path":"/files","class":"network"}"#,
    );
    step(cx, net_handle);
    cx.executor().advance_clock(Duration::from_millis(70));
    cx.run_until_parked();
    step(cx, net_handle);
    while net_lines().is_some() {}
    deliver(cx, net_handle, &thumbed(0, &net_png));
    cx.run_until_parked();
    step(cx, net_handle);
    net_handle
        .update(cx, |shell, _, _| {
            assert!(matches!(
                pictures(shell).map.borrow().slots.get(&0),
                Some(Slot::Ready {
                    capped: Some(_),
                    ..
                })
            ));
        })
        .unwrap();
    std::fs::remove_file(&net_png).unwrap();
    switch(cx, net_handle, View::Grid);
    net_handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            let map = pics.map.borrow();
            assert!(!map.slots.contains_key(&0));
            assert!(!pics.own_pixels(0));
            assert!(map.counters.retired >= 1);
            assert!(map.refresh.contains(&0));
        })
        .unwrap();
    while net_lines().is_some() {}
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    step(cx, net_handle);
    let net_sent: Vec<String> = std::iter::from_fn(&mut net_lines).collect();
    assert!(net_sent
        .iter()
        .filter_map(|line| parse(line).ok())
        .any(|doc| {
            doc.get("c").and_then(Json::as_str) == Some("thumb")
                && doc.get("cacheOnly").and_then(Json::as_bool) == Some(true)
                && doc
                    .get("rows")
                    .and_then(Json::as_array)
                    .is_some_and(|rows| rows.iter().any(|row| row.as_f64() == Some(0.0)))
        }));
    assert!(net_sent.iter().all(|l| !l.contains(r#""refresh":true"#)));
}
