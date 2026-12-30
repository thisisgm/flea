use super::{churn, settled_search};
use super::fixture::{Fixture, Wire, kind, kinds};
use flea::json::{field_bool, field_str, field_usize};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn recursive_attrib_overflow_reports_only_coverage() {
    let f = Fixture::new();
    let deep = f.scope().join("deep");
    fs::create_dir(&deep).unwrap();
    let noise = deep.join("noise");
    fs::write(&noise, b"x").unwrap();
    fs::write(f.scope().join("needle.txt"), b"x").unwrap();
    let mut wire = Wire::new(&f);
    let listing = settled_search(&mut wire, &f.scope(), &f.scope(), "needle");
    wire.send(r#"{"c":"window","start":0,"count":1}"#);
    let batch = wire.until(|line| kind(line) == "rows");
    assert_eq!(field_usize(batch.last().unwrap(), "listing"), Some(listing));
    let max: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wire.pause(|| {
        fs::set_permissions(&noise, fs::Permissions::from_mode(0o600)).unwrap();
        churn(&deep, false, max / 2 + 1);
    });
    let batch = wire.until(|line| kind(line) == "searchcoverage" || kind(line) == "searched");
    assert_eq!(kinds(&batch), ["searchcoverage"]);
    assert_eq!(field_str(&batch[0], "partial_reason").as_deref(), Some("watch_overflow"));
    assert!(wire.settled().is_empty());
    wire.send(r#"{"c":"window","start":0,"count":1}"#);
    let batch = wire.until(|line| kind(line) == "rows");
    assert_eq!(field_usize(batch.last().unwrap(), "listing"), Some(listing));
}

#[test]
fn saturated_deep_attrib_is_silent() {
    assert_saturated_attrib(None);
}

#[test]
fn saturated_attrib_in_displayed_directory_refreshes() {
    assert_saturated_attrib(Some(false));
}

#[test]
fn saturated_attrib_on_displayed_hard_link_refreshes() {
    assert_saturated_attrib(Some(true));
}

fn assert_saturated_attrib(alias: Option<bool>) {
    let capacity = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok());
    if capacity.is_none_or(|capacity| capacity < 4098) {
        eprintln!("SKIP path-cap saturation requires fs.inotify.max_queued_events >= 4098, found {capacity:?}");
        return;
    }

    let f = Fixture::new();
    let deep = f.scope().join("deep");
    fs::create_dir(&deep).unwrap();
    let needle = f.scope().join("needle.txt");
    fs::write(&needle, b"").unwrap();
    let noise: Vec<_> = (0..4097).map(|i| deep.join(format!("noise-{i}"))).collect();
    for path in &noise {
        fs::write(path, b"").unwrap();
    }
    let direct = f.scope().join("unrelated");
    match alias {
        Some(true) => {
            fs::remove_file(&noise[0]).unwrap();
            fs::hard_link(&needle, &noise[0]).unwrap();
        }
        Some(false) => fs::write(&direct, b"").unwrap(),
        None => {}
    }
    // Keep the open-directory watch on a quiet pane while the search watch observes the whole scope.
    let pane = f.scope().join("pane");
    fs::create_dir(&pane).unwrap();
    let mut wire = Wire::new(&f);
    let listing = settled_search(&mut wire, &f.scope(), &pane, "needle");
    wire.pause(|| {
        for path in &noise {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        if alias == Some(false) {
            fs::set_permissions(&direct, fs::Permissions::from_mode(0o600)).unwrap();
        }
    });
    if alias.is_some() {
        let batch = wire.until(|line| kind(line) == "searched");
        assert_eq!(kinds(&batch), ["listed", "rows", "searched"]);
        assert!(!field_bool(batch.last().unwrap(), "partial"));
        assert_eq!(field_usize(&batch[1], "listing"), Some(listing + 1));
    }
    let trailing = wire.settled();
    assert!(trailing.is_empty(), "unexpected wire messages: {:?}", kinds(&trailing));
    wire.send(r#"{"c":"window","start":0,"count":1}"#);
    let batch = wire.until(|line| kind(line) == "rows");
    assert_eq!(field_usize(batch.last().unwrap(), "listing"), Some(listing + usize::from(alias.is_some())));
}
