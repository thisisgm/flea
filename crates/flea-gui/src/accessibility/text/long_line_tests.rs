//! A line past 255 characters is a chain of runs whose local indices all fit `u8`.
use super::*;

fn line(text: &str) -> (Vec<Span>, Vec<Node>) {
    runs(text, |index| NodeId(100 + index as u64))
        .into_iter()
        .unzip()
}

fn request(entry: &Entry, spans: &[Span], anchor: TextPosition, focus: TextPosition) -> Request {
    Request {
        generation: entry.generation,
        revision: entry.revision,
        selection: line_index(spans, anchor).zip(line_index(spans, focus)),
    }
}

#[test]
fn a_word_past_the_first_run_keeps_its_own_start() {
    let text = "a ".repeat(128) + "target";
    let (spans, nodes) = line(&text);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].character_lengths().len(), 255);
    assert_eq!(nodes[1].value(), Some(" target"));
    assert_eq!(nodes[1].word_starts(), &[1]);
    assert_eq!(spans[1].start + 1, 256, "the word's whole-line offset");
    assert_eq!(nodes[0].next_on_line(), Some(spans[1].node));
    assert_eq!(nodes[1].previous_on_line(), Some(spans[0].node));
    assert_eq!(
        (nodes[0].previous_on_line(), nodes[1].next_on_line()),
        (None, None)
    );
}

#[test]
fn runs_rebuild_the_line_and_its_words_at_every_boundary_length() {
    for length in [254, 255, 256, 257, 509, 510, 511, 765, 766] {
        for unit in ["ab ", "\u{e9}\u{1f980}\u{732b} x", "longword"] {
            let text: String = unit.chars().cycle().take(length).collect();
            let (spans, nodes) = line(&text);
            assert_eq!(nodes.len(), length.div_ceil(RUN), "{length} {unit:?}");
            let value: String = nodes.iter().filter_map(Node::value).collect();
            assert_eq!(value, text);
            let mut words = Vec::new();
            for (span, node) in spans.iter().zip(&nodes) {
                assert_eq!(span.len, node.character_lengths().len());
                let bytes = node.character_lengths().iter().map(|&len| usize::from(len));
                assert_eq!(bytes.sum::<usize>(), node.value().map_or(0, str::len));
                words.extend(
                    node.word_starts()
                        .iter()
                        .map(|&at| span.start + usize::from(at)),
                );
            }
            let expected: Vec<_> = text
                .unicode_word_indices()
                .map(|(byte, _)| text[..byte].chars().count())
                .collect();
            assert_eq!(words, expected, "{length} {unit:?}");
        }
    }
}

#[test]
fn selections_cross_runs_in_both_directions_over_multibyte_text() {
    let mut entry = Entry::default();
    entry.begin(&"\u{e9}\u{1f980} \u{732b}".repeat(150));
    let (spans, _) = line(&entry.text);
    let byte = |text: &str, index| text.chars().take(index).map(char::len_utf8).sum::<usize>();
    for (anchor, focus) in [
        (250, 260),
        (260, 250),
        (254, 255),
        (255, 256),
        (256, 254),
        (10, 600),
        (600, 0),
        (255, 255),
    ] {
        let at = |index| run_position(&spans, index).expect("inside the line");
        assert!(request(&entry, &spans, at(anchor), at(focus)).apply(&mut entry));
        let (from, to) = (anchor.min(focus), anchor.max(focus));
        assert_eq!(
            entry.selected,
            byte(&entry.text, from)..byte(&entry.text, to)
        );
        assert_eq!(entry.reversed, focus < anchor);
        assert_eq!(selection(&entry), (anchor, focus));
    }
    // The end of one run and the start of the next name the same character.
    let end = TextPosition {
        node: spans[0].node,
        character_index: 255,
    };
    assert_eq!(line_index(&spans, end), Some(255));
    assert_eq!(
        run_position(&spans, 255).map(|at| at.node),
        Some(spans[1].node)
    );
}

#[test]
fn an_endpoint_outside_the_runs_moves_nothing() {
    let entry_text = "\u{e9}".repeat(300);
    let (spans, _) = line(&entry_text);
    let at = |node, character_index| TextPosition {
        node: NodeId(node),
        character_index,
    };
    assert_eq!(line_index(&spans, at(101, 45)), Some(300));
    assert_eq!(line_index(&spans, at(101, 46)), None, "past the last run");
    assert_eq!(line_index(&spans, at(100, 256)), None, "past a full run");
    assert_eq!(line_index(&spans, at(7, 0)), None, "another field's run");
}
