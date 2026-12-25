//! Held-line bounds while a CSV scrolls down, up and in zigzags, plus overlapping replies, truncation, lossy text and a bare CR.
use super::engine::{look, measure, open, pump, Engine};
use super::*;

fn whole_feed(text: &str, delim: char, rows: usize) -> Feed {
    let mut feed = Feed::new(Some(delim), look());
    feed.set_view(rows, 2);
    feed.answer_plain(text);
    let table = feed.job().run();
    feed.apply(table);
    while feed.wants_measure(f64::INFINITY) {
        feed.measure(f64::INFINITY, &mut measure);
    }
    feed
}

fn feed_reply(feed: &mut Feed, reply: &Reply) {
    feed.sent(reply.token);
    assert!(feed.answered(reply));
    let table = feed.job().run();
    feed.apply(table);
    while feed.wants_measure(f64::INFINITY) {
        feed.measure(f64::INFINITY, &mut measure);
    }
}

fn assert_visible_matches(feed: &Feed, baseline: &Feed, top: usize, rows: usize, label: &str) {
    for rec in top..(top + rows).min(baseline.records + 1) {
        assert_eq!(
            feed.table.at_record(rec),
            baseline.table.at_record(rec),
            "{label}: visible record {rec} at top {top}"
        );
    }
}

#[test]
fn csv_feed_continuous_upward_and_zigzag_scroll_stays_strictly_bounded() {
    let mut text = String::from("id,name,amount,score,note\n");
    for i in 1..10_000 {
        text.push_str(&format!(
            "{i},item_{i},{:.2},{},note_{i}\n",
            i as f64 * 1.25,
            i % 100
        ));
    }
    let rows = 40;
    let baseline = whole_feed(&text, ',', rows);
    let (mut feed, mut engine) = open(&text, ',', look(), rows);
    let mut steps = 0usize;

    // Scroll continuously down to the end in 40-row steps.
    for top in (2..=9_961).step_by(rows) {
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        steps += 1;
        assert!(
            feed.held.len() <= HELD_CAP,
            "downward top={top}: held {} exceeded HELD_CAP {HELD_CAP}",
            feed.held.len()
        );
        assert_visible_matches(&feed, &baseline, top, rows, "down");
    }

    // Scroll continuously back up to the top in 40-row steps (each reply once fused the held lines into one block).
    let asked = engine.asks.len();
    for top in (2..9_962).step_by(rows).rev() {
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        steps += 1;
        assert!(
            feed.held.len() <= HELD_CAP,
            "upward top={top}: held {} exceeded HELD_CAP {HELD_CAP}",
            feed.held.len()
        );
        assert!(
            feed.folded.len() <= HELD_CAP,
            "upward top={top}: folded {} exceeded HELD_CAP {HELD_CAP}",
            feed.folded.len()
        );
        assert_visible_matches(&feed, &baseline, top, rows, "up");
    }
    let read_again: usize = engine.asks[asked..].iter().map(|ask| ask.count).sum();
    assert!(
        read_again <= 10_000,
        "lines still held were asked for again: {read_again}"
    );

    // Zigzag across the middle in mixed small and page-sized steps.
    let mut top = 5_000usize;
    for delta in [
        120isize, -40, 200, -160, -40, -15, -15, -15, 300, -80, -80, -80, 40, -120,
    ] {
        top = top.saturating_add_signed(delta).clamp(2, 9_961);
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        steps += 1;
        assert!(
            feed.held.len() <= HELD_CAP,
            "zigzag top={top}: held {} exceeded HELD_CAP {HELD_CAP}",
            feed.held.len()
        );
        assert_visible_matches(&feed, &baseline, top, rows, "zigzag");
    }

    assert!(
        feed.counters.lines_parsed <= (steps + 20) * HELD_CAP,
        "lines_parsed {} must remain linear in steps {steps}",
        feed.counters.lines_parsed
    );
}

#[test]
fn csv_feed_multiline_quotes_upward_scroll_and_overlapping_replies_stay_bounded() {
    let mut text = String::from("id,val,note\n");
    for i in 1..=3_600 {
        if i % 53 == 0 {
            text.push_str(&format!(
                "{i},{},\"a_{i}, \"\"q\"\"\nb_{i}\nc_{i}\"\n",
                i * 10
            ));
        } else {
            text.push_str(&format!("{i},{},plain_{i}\n", i * 10));
        }
    }
    let rows = 40;
    let baseline = whole_feed(&text, ',', rows);
    let (mut feed, mut engine) = open(&text, ',', look(), rows);

    for top in (2..=3_560).step_by(rows) {
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        assert!(feed.held.len() <= HELD_CAP, "down top={top}");
    }
    for top in (2..3_561).step_by(rows).rev() {
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        assert!(
            feed.held.len() <= HELD_CAP,
            "multiline upward top={top}: held {}",
            feed.held.len()
        );
        assert_visible_matches(&feed, &baseline, top, rows, "multiline-up");
    }
    for top in (2..2_401).step_by(15).rev() {
        feed.set_view(rows, top);
        pump(&mut feed, &mut engine);
        assert!(
            feed.held.len() <= HELD_CAP,
            "multiline small upward top={top}: held {}",
            feed.held.len()
        );
        assert_visible_matches(&feed, &baseline, top, rows, "multiline-small-up");
    }

    // Synthetic overlapping upward replies (mimics overlapping 120-line replies over held blocks).
    let (mut overlap_feed, mut overlap_engine) = open(&text, ',', look(), rows);
    pump(&mut overlap_feed, &mut overlap_engine);
    for top in (2..=3_560).step_by(rows) {
        overlap_feed.set_view(rows, top);
        pump(&mut overlap_feed, &mut overlap_engine);
    }
    for top in (82..3_401).step_by(rows).rev() {
        overlap_feed.set_view(rows, top);
        let rep = overlap_engine.reply(&Ask {
            record: top - rows,
            first: top - rows,
            count: rows * 3,
        });
        feed_reply(&mut overlap_feed, &rep);
        assert!(
            overlap_feed.held.len() <= HELD_CAP,
            "overlapping upward top={top}: held {}",
            overlap_feed.held.len()
        );
        assert_visible_matches(&overlap_feed, &baseline, top, rows, "overlap-up");
    }
}

#[test]
fn csv_feed_truncation_invalid_utf8_and_standalone_cr() {
    // The file is cut to 1,200 lines while later ones are held, then to nothing.
    let make_csv = |count: usize| -> String {
        let mut s = String::from("id,val\n");
        for i in 1..count {
            s.push_str(&format!("{i},v{i}\n"));
        }
        s
    };
    let full = make_csv(2_500);
    let (mut feed, mut engine) = open(&full, ',', look(), 40);
    for top in (2..=2_460).step_by(200) {
        feed.set_view(40, top);
        pump(&mut feed, &mut engine);
    }
    assert_eq!(feed.total, 2_500);
    assert!(feed.held.keys().any(|&line| line > 1_200));

    let truncated = make_csv(1_200);
    let trunc_base = whole_feed(&truncated, ',', 40);
    engine = Engine::new(&truncated, ',');
    feed.set_view(40, 1_150);
    pump(&mut feed, &mut engine);
    assert_eq!(feed.total, 1_200);
    assert_eq!(feed.records, 1_200);
    assert!(
        feed.held.keys().all(|&line| line <= 1_200),
        "lines past truncated total must be dropped"
    );
    assert_visible_matches(&feed, &trunc_base, 1_150, 40, "truncated");

    // Truncate to empty file (total == 0).
    let empty_reply = Reply {
        token: 9_999,
        state: Answer::Plain,
        first: 1,
        total: 0,
        records: 0,
        first_record: 0,
        lines: Vec::new(),
    };
    feed_reply(&mut feed, &empty_reply);
    assert_eq!(feed.total, 0);
    assert_eq!(feed.records, 0);
    assert!(feed.held.is_empty());
    assert!(feed.table.header.is_none());
    assert_eq!(feed.body_rows(), 0);
    assert!(feed.ask().is_none(), "empty truncated file stops asking");

    // Invalid UTF-8 as codereply decodes it, and a bare CR that stays cell text beside CRLF line ends.
    let raw: &[u8] = b"id,note\r\n1,bad\xffbyte\r\n2,cr\rmid\n3,\"q\rline\"\r\n";
    let decoded = String::from_utf8_lossy(raw);
    let (mut utf_feed, mut utf_engine) = open(&decoded, ',', look(), 10);
    pump(&mut utf_feed, &mut utf_engine);
    assert_eq!(
        utf_feed.table.header,
        Some(vec!["id".into(), "note".into()])
    );
    assert_eq!(
        utf_feed.table.at_record(2).unwrap().cells,
        vec!["1", "bad\u{fffd}byte"]
    );
    assert_eq!(
        utf_feed.table.at_record(3).unwrap().cells,
        vec!["2", "cr\rmid"]
    );
    assert_eq!(
        utf_feed.table.at_record(4).unwrap().cells,
        vec!["3", "q\rline"]
    );
}
