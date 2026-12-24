use super::*;
use crate::backend::Backend;

const WALK: Duration = Duration::from_millis(400);

fn held(names: impl IntoIterator<Item = String>) -> Held {
    let rows: Vec<_> = names
        .into_iter()
        .map(|name| RowFacts {
            name,
            dir: true,
            ..Default::default()
        })
        .collect();
    Held {
        total: rows.len(),
        rows,
        ..Default::default()
    }
}

fn many(count: usize) -> Held {
    held((0..count).map(|row| format!("d{row:04}")))
}

#[test]
fn a_walk_cut_twice_without_an_answer_rests_even_with_no_figure() {
    let held = many(1);
    let start = Instant::now();
    let mut rests = Rests {
        asked: Some(start),
        ..Default::default()
    };
    let first = start + WALK;
    rests.cut(&held, &[0], first);
    for drawn in [true, false] {
        assert_eq!(rests.until("d0000", drawn, first), None, "one cut");
    }
    rests.asked = Some(first);
    let second = first + WALK;
    rests.cut(&held, &[0], second);
    for drawn in [true, false] {
        assert_eq!(
            rests.until("d0000", drawn, second),
            Some(second + WALK * FACTOR)
        );
    }
    rests.answered(&held, 0, Duration::from_secs(9), second);
    assert_eq!(rests.until("d0000", true, second), Some(second + LONGEST));
    assert_eq!(rests.until("d0000", false, second), None);
}

#[test]
fn an_answer_the_backend_still_held_rests_nothing_and_ends_the_cuts() {
    let held = many(1);
    let now = Instant::now();
    let mut rests = Rests {
        asked: Some(now),
        ..Default::default()
    };
    rests.answered(&held, 0, Duration::ZERO, now);
    assert!(rests.names.is_empty());
    rests.cut(&held, &[0], now + WALK);
    rests.answered(&held, 0, Duration::ZERO, now + WALK);
    assert!(rests.names.is_empty());
}

#[test]
fn the_rests_drop_what_expired_and_then_the_oldest() {
    let held = many(CAP + 10);
    let start = Instant::now();
    let mut rests = Rests::default();
    for row in 0..CAP + 10 {
        rests.answered(&held, row, WALK, start + Duration::from_millis(row as u64));
    }
    assert_eq!(rests.names.len(), CAP);
    assert!(!rests.names.contains_key("d0009"));
    assert!(rests.names.contains_key("d0010"));
    // A whole screen of first cuts still counts in a full table.
    let cut: Vec<_> = (0..10).collect();
    let now = start + Duration::from_secs(1);
    rests.asked = Some(start);
    rests.cut(&held, &cut, now);
    assert_eq!(rests.names.len(), CAP);
    assert!(cut
        .iter()
        .all(|row| rests.names[&held.rows[*row].name].cuts == 1));
    // Every answered rest is over by now, and only the cuts still owe a count.
    let later = now + WALK * FACTOR;
    rests.answered(&held, 20, WALK, later);
    assert_eq!(rests.names.len(), cut.len() + 1);
}

#[test]
fn a_walk_reports_its_own_time() {
    let took = |line| took(&flea::jsondoc::parse(line).unwrap());
    assert_eq!(took(r#"{"ms":12.500}"#), Duration::from_micros(12_500));
    for line in [
        r#"{"ms":0.000}"#,
        r#"{"ms":-0.0}"#,
        r#"{"ms":-1}"#,
        r#"{"ms":-1e300}"#,
        r#"{"ms":"NaN"}"#,
        r#"{"ms":null}"#,
        "{}",
    ] {
        assert_eq!(took(line), Duration::ZERO, "{line}");
    }
    for line in [r#"{"ms":1e18}"#, r#"{"ms":1e300}"#] {
        assert_eq!(took(line), LONGEST, "{line}");
    }
    // The document parser may refuse these, so the field is also read as it would stand.
    for (ms, want) in [
        ("1e400", LONGEST),
        ("inf", LONGEST),
        ("NaN", Duration::ZERO),
    ] {
        let line = Json::Obj(vec![("ms".into(), Json::Num(ms.into()))]);
        assert_eq!(super::took(&line), want, "{ms}");
    }
}

#[gpui::test]
fn a_paused_or_forgotten_pane_keeps_no_wake(_cx: &mut gpui::TestAppContext) {
    let (backend, _lines) = Backend::test_lines();
    let mut state = State::default();
    state.rests.task = Some(Task::ready(()));
    state.pause(&backend);
    assert!(state.rests.task.is_none());
    state.rests.task = Some(Task::ready(()));
    state.forget();
    assert!(state.rests.task.is_none());
}
