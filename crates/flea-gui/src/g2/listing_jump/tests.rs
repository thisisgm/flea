use super::{
    jump::{Jump, PaneSeam},
    present, wire,
};
use crate::g2::listing_filter::filter::{LineKey, Refused};
use flea::i18n::I18n;

struct Stub {
    listing: usize,
    total: usize,
    cursor: Option<usize>,
    shown: Option<Vec<usize>>,
    jumps: Vec<usize>,
}

impl Stub {
    fn new(total: usize) -> Self {
        Self {
            listing: 1,
            total,
            cursor: (total > 0).then_some(0),
            shown: None,
            jumps: Vec::new(),
        }
    }
}

impl PaneSeam for Stub {
    fn listing(&self) -> usize {
        self.listing
    }
    fn total(&self) -> usize {
        self.total
    }
    fn cursor(&self) -> Option<usize> {
        self.cursor
    }
    fn shown(&self) -> Option<&[usize]> {
        self.shown.as_deref()
    }
    fn jump_to(&mut self, row: usize) {
        self.cursor = Some(row);
        self.jumps.push(row);
    }
}

#[test]
fn wire_roundtrip_and_stale_rejection() {
    assert_eq!(
        wire::request(3, "ab\"c"),
        "{\"c\":\"fuzzyjump\",\"query\":\"ab\\\"c\",\"id\":3}\n"
    );
    let line = r#"{"t":"fuzzyjumped","id":3,"query":"ab","n":10,"rows":[1,4,8],"best":1,"listing":2,"ms":0.2}"#;
    assert_eq!(wire::read(line, Some(4)), Ok(wire::Line::Stale));
    assert_eq!(wire::read(line, None), Ok(wire::Line::Stale));
    let Ok(wire::Line::Answer(ans)) = wire::read(line, Some(2)) else {
        panic!("expected answer");
    };
    assert_eq!(ans.rows, Some(vec![1, 4, 8]));
    assert_eq!(ans.best, Some(1));
    assert_eq!(ans.listing, 2);
}

#[test]
fn typing_jumping_commit_cycling_and_escape_flow() {
    let mut jump = Jump::default();
    let mut pane = Stub::new(20);
    jump.start();
    assert!(jump.typing());
    let asked = jump.typed("ab", &pane).expect("request");
    assert_eq!(asked.query, "ab");

    let answer = wire::Answer {
        id: asked.id,
        query: "ab".into(),
        listing: 1,
        total: 20,
        rows: Some(vec![2, 7, 14]),
        best: Some(1),
    };
    assert_eq!(jump.receive(answer, &mut pane), Ok(()));
    assert_eq!(pane.cursor, Some(7));

    // Enter commits strip while keeping matches for n/N cycling.
    let (consumed, req) = jump.line_key(LineKey::Enter, &pane);
    assert!(consumed && req.is_none());
    assert!(!jump.typing());
    assert!(jump.standing());

    assert!(jump.step_match(true, &mut pane));
    assert_eq!(pane.cursor, Some(14));
    assert!(jump.step_match(true, &mut pane));
    assert_eq!(pane.cursor, Some(2));
    assert!(jump.step_match(false, &mut pane));
    assert_eq!(pane.cursor, Some(14));

    jump.close();
    assert!(!jump.up());
    assert!(jump.matches(1).is_none());
}

#[test]
fn stale_listing_answer_is_refused() {
    let mut jump = Jump::default();
    let mut pane = Stub::new(10);
    jump.start();
    let asked = jump.typed("a", &pane).unwrap();
    pane.listing = 2;
    let answer = wire::Answer {
        id: asked.id,
        query: "a".into(),
        listing: 1,
        total: 10,
        rows: Some(vec![0]),
        best: Some(0),
    };
    assert_eq!(jump.receive(answer, &mut pane), Err(Refused::Stale));
}

#[test]
fn counter_formats_label_and_compact_match_position() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let catalog = I18n::load(flea::i18n::Paths {
        omarchy: root.join("nonexistent-omarchy"),
        language_file: root.join("nonexistent-language"),
        catalogs: vec![crate::test_catalogs::english_only()],
    });
    let mut jump = Jump::default();
    let mut pane = Stub::new(20);
    jump.start();
    assert_eq!(present::summary(&jump, 1, pane.cursor, &catalog), "Jump to");
    let asked = jump.typed("ab", &pane).unwrap();
    let _ = jump.receive(
        wire::Answer {
            id: asked.id,
            query: "ab".into(),
            listing: 1,
            total: 20,
            rows: Some(vec![1, 5, 9, 12]),
            best: Some(2),
        },
        &mut pane,
    );
    assert_eq!(present::summary(&jump, 1, pane.cursor, &catalog), "3 / 4");
    assert_eq!(present::summary(&jump, 1, Some(3), &catalog), "0 / 4");
}

#[test]
fn pinned_filter_keep_and_cursor_move_semantics() {
    let mut jump = Jump::default();
    let mut pane = Stub::new(20);
    // Unsorted close-match shown list still filters via O(N+M) bitset keep().
    pane.shown = Some(vec![14, 2, 7]);
    jump.start();
    let first = jump.typed("a", &pane).unwrap();
    let second = jump.typed("b", &pane).unwrap();
    assert_eq!(
        jump.receive(
            wire::Answer {
                id: first.id,
                query: "a".into(),
                listing: 1,
                total: 20,
                rows: Some(vec![1, 2, 7, 14, 19]),
                best: Some(2),
            },
            &mut pane,
        ),
        Ok(())
    );
    assert_eq!(pane.cursor, Some(7));
    assert_eq!(jump.matches(1).as_deref(), Some(&[2, 7, 14][..]));

    // Rapid second typed query still jumps when only the first jump moved the cursor.
    assert_eq!(
        jump.receive(
            wire::Answer {
                id: second.id,
                query: "ab".into(),
                listing: 1,
                total: 20,
                rows: Some(vec![2, 14]),
                best: Some(1),
            },
            &mut pane,
        ),
        Ok(())
    );
    assert_eq!(pane.cursor, Some(14));

    // A refresh (renumbered) updates matches without moving cursor.
    pane.listing = 2;
    let refreshed = jump.renumbered(&pane).unwrap();
    assert_eq!(
        jump.receive(
            wire::Answer {
                id: refreshed.id,
                query: "ab".into(),
                listing: 2,
                total: 20,
                rows: Some(vec![2, 7]),
                best: Some(0),
            },
            &mut pane,
        ),
        Ok(())
    );
    assert_eq!(pane.cursor, Some(14));
    assert_eq!(jump.matches(2).as_deref(), Some(&[2, 7][..]));
}

#[test]
fn jump_strip_uses_warning_tone_only_for_zero_match_counter() {
    use crate::g2::listing_filter::present::SummaryTone;

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let i18n = I18n::load(flea::i18n::Paths {
        omarchy: root.join("nonexistent-omarchy"),
        language_file: root.join("nonexistent-language"),
        catalogs: vec![crate::test_catalogs::english_only()],
    });
    let mut jump = Jump::default();
    let mut pane = Stub::new(5);
    jump.start();

    assert_eq!(
        present::strip(&jump, 1, Some(0), &i18n).summary_tone,
        SummaryTone::Neutral
    );

    let hit_req = jump.typed("con", &pane).unwrap();
    jump.receive(
        wire::Answer {
            id: hit_req.id,
            query: "con".into(),
            listing: 1,
            total: 5,
            rows: Some(vec![1, 2]),
            best: Some(0),
        },
        &mut pane,
    )
    .unwrap();
    let hit_strip = present::strip(&jump, 1, Some(1), &i18n);
    assert_eq!(hit_strip.summary.as_ref(), "1 / 2");
    assert_eq!(hit_strip.summary_tone, SummaryTone::Neutral);

    let miss_req = jump.typed("z", &pane).unwrap();
    jump.receive(
        wire::Answer {
            id: miss_req.id,
            query: "conz".into(),
            listing: 1,
            total: 5,
            rows: Some(vec![]),
            best: None,
        },
        &mut pane,
    )
    .unwrap();
    let miss_strip = present::strip(&jump, 1, Some(1), &i18n);
    assert_eq!(miss_strip.summary.as_ref(), "0 / 0");
    assert_eq!(miss_strip.summary_tone, SummaryTone::Warning);
}

#[test]
fn step_match_cancels_pending_move_after_cycling_back_to_origin() {
    let mut jump = Jump::default();
    let mut pane = Stub::new(10);
    jump.start();

    let initial = jump.typed("n", &pane).unwrap();
    jump.receive(
        wire::Answer {
            id: initial.id,
            query: "n".into(),
            listing: 1,
            total: 10,
            rows: Some(vec![1, 4, 7]),
            best: Some(0),
        },
        &mut pane,
    )
    .unwrap();
    assert_eq!(pane.cursor, Some(1));

    // Edit query while cursor sits on row 1, then commit before the answer returns.
    let pending = jump.typed("a", &pane).unwrap();
    jump.commit();
    assert!(jump.standing());

    // Cycle forward (n) to row 4, then backward (N) back to starting row 1.
    assert!(jump.step_match(true, &mut pane));
    assert_eq!(pane.cursor, Some(4));
    assert!(jump.step_match(false, &mut pane));
    assert_eq!(pane.cursor, Some(1));

    // Late answer arrives: highlights update, but cursor stays on the user-chosen row 1.
    jump.receive(
        wire::Answer {
            id: pending.id,
            query: "na".into(),
            listing: 1,
            total: 10,
            rows: Some(vec![7]),
            best: Some(0),
        },
        &mut pane,
    )
    .unwrap();
    assert_eq!(pane.cursor, Some(1));
    assert_eq!(jump.matches(1).as_deref(), Some(&[7][..]));
}
