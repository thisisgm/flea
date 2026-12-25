//! Bounded held-line eviction, scroll-back, and cross-edge quote equality tests.
use super::engine::{look, measure, open, pump, Engine};
use super::*;

fn feed_reply(feed: &mut Feed, reply: &Reply) {
    feed.sent(reply.token);
    assert!(feed.answered(reply));
    let table = feed.job().run();
    feed.apply(table);
    while feed.wants_measure(f64::INFINITY) {
        feed.measure(f64::INFINITY, &mut measure);
    }
}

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

#[test]
fn csv_feed_scroll_bounds_held_lines_and_parses_linearly() {
    let mut text = String::from("id,name,amount,score,note\n");
    for i in 1..20_000 {
        text.push_str(&format!(
            "{i},item_{i},{:.2},{},note_{i}\n",
            i as f64 * 1.25,
            i % 100
        ));
    }
    let (mut feed, mut engine) = open(&text, ',', look(), 40);
    for top in (2..=19_602).step_by(400) {
        feed.set_view(40, top);
        pump(&mut feed, &mut engine);
    }
    // Unbounded main parses ~151k lines across 50 steps; bounded held stays under 75k.
    assert!(
        feed.held.len() <= HELD_CAP,
        "held lines must stay bounded, got {}",
        feed.held.len()
    );
    assert!(
        feed.folded.len() <= HELD_CAP,
        "folded entries must drop with evicted blocks, got {}",
        feed.folded.len()
    );
    assert!(
        feed.counters.lines_parsed <= 50 * HELD_CAP,
        "each step must parse at most HELD_CAP lines, got {}",
        feed.counters.lines_parsed
    );
}

#[test]
fn csv_feed_chunks_in_any_order_match_whole_table() {
    let long_cell = "x".repeat(4096);
    let fixtures: Vec<(&str, char, String)> = vec![
        (
            "crlf_uneven_quoted",
            ',',
            format!(
                "\u{feff}\"Full\r\nname\",Amount,Note\r\n\
                 Alice,10,\"line1\r\nline2\r\nline3\"\r\n\
                 Bob,2000\r\n\
                 \"Carol \"\"C\"\"\",3,a,extra_col_4,extra_col_5\r\n\
                 Dave,4,\"{}\"\r\n\
                 Eve,5,\"split\r\nacross\"\r\n\
                 Frank,6,ok\r\n\
                 Grace,7,\"tail\r\nstill\r\nopen\"\r\n",
                long_cell
            ),
        ),
        (
            "tsv_commas_and_quotes",
            '\t',
            "id\tnote\tval\n\
             1\t\"a,b\nc,d\"\t10\n\
             2\tplain,text\t200\n\
             3\t\"x\ny\nz\"\t3\textra\n\
             4\tend\t4\n"
                .to_string(),
        ),
        (
            "converted_workbook_sheet",
            ',',
            "\"Account\",\"Q1\",\"Q2\",\"Notes\"\n\
             \"Sales\",\"1,234.50\",\"2,345.00\",\"Multi\nline\ncell\"\n\
             \"R&D\",\"500.00\",\"600.00\",\"\"\n\
             \"Total\",\"1,734.50\",\"2,945.00\",\"Final\"\n"
                .to_string(),
        ),
    ];

    for (name, delim, text) in &fixtures {
        let baseline = whole_feed(text, *delim, 20);
        let lines = csv::plain_lines(text);
        let total = lines.len();
        let records = baseline.records;

        let mut engine = Engine::new(text, *delim);
        let all_aligned: Vec<Reply> = (1..=records)
            .map(|rec| {
                engine.reply(&Ask {
                    record: rec,
                    first: rec,
                    count: 1,
                })
            })
            .collect();
        let orders: Vec<Vec<usize>> = vec![
            (0..records).collect(),
            std::iter::once(0).chain((1..records).rev()).collect(),
            (0..records).rev().collect(),
            (0..records)
                .filter(|i| i % 2 == 1)
                .chain((0..records).filter(|i| i % 2 == 0))
                .collect(),
        ];
        for (ord_idx, order) in orders.iter().enumerate() {
            let mut feed = Feed::new(Some(*delim), look());
            feed.set_view(20, 2);
            feed.first_to = records;
            for &i in order {
                feed_reply(&mut feed, &all_aligned[i]);
            }
            assert_eq!(feed.table, baseline.table, "{name} aligned order {ord_idx}");
            assert_eq!(
                feed.widths, baseline.widths,
                "{name} widths order {ord_idx}"
            );
            assert_eq!(
                feed.rights, baseline.rights,
                "{name} rights order {ord_idx}"
            );
            let nums: Vec<usize> = feed
                .table
                .rows
                .iter()
                .map(|r| csv::row_number(r.record))
                .collect();
            let base: Vec<usize> = baseline
                .table
                .rows
                .iter()
                .map(|r| csv::row_number(r.record))
                .collect();
            assert_eq!(nums, base, "{name} row numbers order {ord_idx}");
        }

        let chunks: Vec<(usize, Vec<String>)> = (0..total)
            .step_by(2)
            .map(|s| (s + 1, lines[s..(s + 2).min(total)].to_vec()))
            .collect();
        for rev in [false, true] {
            let mut feed = Feed::new(Some(*delim), look());
            feed.set_view(20, 2);
            feed.first_to = records;
            let iter: Vec<usize> = if rev {
                (0..chunks.len()).rev().collect()
            } else {
                (0..chunks.len()).collect()
            };
            for (step, idx) in iter.into_iter().enumerate() {
                let (first, chunk_lines) = &chunks[idx];
                let rep = Reply {
                    token: (step + 1) as u64,
                    state: Answer::Plain,
                    first: *first,
                    total,
                    records,
                    first_record: if *first == 1 { 1 } else { 0 },
                    lines: chunk_lines.clone(),
                };
                feed_reply(&mut feed, &rep);
            }
            assert_eq!(feed.table, baseline.table, "{name} unaligned rev={rev}");
            assert_eq!(
                feed.widths, baseline.widths,
                "{name} unaligned widths rev={rev}"
            );
        }
    }
}

#[test]
fn csv_feed_multiline_quotes_and_random_jumps_past_held_cap_match_whole_table() {
    let mut text = String::from("id,val,note\n");
    for i in 1..=3_000 {
        if i % 199 == 0 {
            text.push_str(&format!(
                "{i},{},\"line_a_{i}\nline_b_{i}\nline_c_{i}\"\n",
                i * 10
            ));
        } else if i == 1_500 {
            text.push_str(&format!("{i},{},{}\n", i * 10, "W".repeat(40)));
        } else {
            text.push_str(&format!("{i},{},e{i}\n", i * 10));
        }
    }
    let baseline = whole_feed(&text, ',', 24);
    let (mut feed, mut engine) = open(&text, ',', look(), 24);

    // Scroll down past HELD_CAP, then scroll up and jump in mixed order.
    for top in (2..=2_978).step_by(60) {
        feed.set_view(24, top);
        pump(&mut feed, &mut engine);
        while feed.wants_measure(f64::INFINITY) {
            feed.measure(f64::INFINITY, &mut measure);
        }
        assert!(feed.held.len() <= HELD_CAP);
    }
    assert_eq!(feed.widths, baseline.widths, "widening survived eviction");
    assert_eq!(feed.table.cols, baseline.table.cols);

    // Dropped block is asked for again cleanly on scroll back and random jumps.
    let asks_before = engine.asks.len();
    for top in [1_490, 200, 2_800, 595, 1_990, 2, 1_195, 2_978, 400] {
        feed.set_view(24, top);
        pump(&mut feed, &mut engine);
        for rec in top..(top + 24).min(baseline.records + 1) {
            assert_eq!(
                feed.table.at_record(rec),
                baseline.table.at_record(rec),
                "visible row {rec} at top {top}"
            );
            assert_eq!(csv::row_number(rec), rec - 1);
        }
        assert!(feed.held.len() <= HELD_CAP);
        assert!(feed.folded.len() <= HELD_CAP);
    }
    assert!(
        engine.asks.len() > asks_before,
        "dropped blocks are re-asked on scroll back"
    );

    // In-place wider edit and file growth while open.
    let edited = text.replace("e500", &"Z".repeat(60));
    engine = Engine::new(&edited, ',');
    feed.set_view(24, 2_900);
    pump(&mut feed, &mut engine);
    feed.set_view(24, 495);
    pump(&mut feed, &mut engine);
    while feed.wants_measure(f64::INFINITY) {
        feed.measure(f64::INFINITY, &mut measure);
    }
    assert_eq!(feed.table.at_record(501).unwrap().cells[2], "Z".repeat(60));
    assert_eq!(feed.widths[2], 60.0 * 7.2);

    let grown = format!("{edited}3001,30010,added\n");
    engine = Engine::new(&grown, ',');
    feed.set_view(24, 2_990);
    pump(&mut feed, &mut engine);
    assert_eq!(feed.records, 3_002);
    assert_eq!(
        feed.table.at_record(3_002).unwrap().cells,
        vec!["3001", "30010", "added"]
    );
}

#[test]
fn csv_feed_cross_block_open_quote_stays_protected_past_held_cap() {
    // 2,000 lines with an open quote crossing an unaligned block edge at line 1,999->2,000.
    let mut lines = vec!["id,note".to_string()];
    for i in 1..1_998 {
        lines.push(format!("{i},ok_{i}"));
    }
    lines.push("1998,\"open_edge".to_string());
    lines.push("close_edge\"".to_string());
    let total = lines.len();
    let records = total - 1;
    let baseline = whole_feed(&format!("{}\n", lines.join("\n")), ',', 24);

    let mut feed = Feed::new(Some(','), look());
    feed.set_view(24, 2);
    feed.first_to = 48;
    for (tok, start) in (0..1_999).step_by(400).enumerate() {
        let end = (start + 400).min(1_999);
        feed.set_view(24, (start + 1).max(2));
        let rep = Reply {
            token: (tok + 1) as u64,
            state: Answer::Plain,
            first: start + 1,
            total,
            records,
            first_record: start + 1,
            lines: lines[start..end].to_vec(),
        };
        feed_reply(&mut feed, &rep);
    }
    assert_eq!(
        feed.table.open.len(),
        1,
        "line 1,999 is an open quoted record"
    );
    feed.set_view(24, 1_990);
    let tail = Reply {
        token: 99,
        state: Answer::Plain,
        first: 2_000,
        total,
        records,
        first_record: 0,
        lines: lines[1_999..].to_vec(),
    };
    feed_reply(&mut feed, &tail);
    assert!(
        feed.table.open.is_empty(),
        "open quote closed across block edge"
    );
    assert_eq!(
        feed.table.at_record(1_999),
        baseline.table.at_record(1_999),
        "cross-edge quoted record matches whole parse"
    );
}
