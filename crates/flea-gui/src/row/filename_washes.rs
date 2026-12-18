use gpui::{LineLayout, Pixels};

/// Match ranges are in shaped bytes and sorted in logical order.
pub(crate) fn washes(
    line: &LineLayout,
    spans: &[(usize, usize)],
    rtl: bool,
) -> Vec<(Pixels, Pixels)> {
    if !rtl {
        return spans
            .iter()
            .map(|&(start, end)| (line.x_for_index(start), line.x_for_index(end)))
            .collect();
    }
    if spans.is_empty() {
        return Vec::new();
    }
    let mut glyphs: Vec<_> = line.runs.iter().flat_map(|run| run.glyphs.iter()).collect();
    glyphs.sort_unstable_by(|a, b| f32::from(a.position.x).total_cmp(&f32::from(b.position.x)));
    let mut intervals = Vec::new();
    let mut start = None;
    for cluster in glyphs.chunk_by(|a, b| a.position.x == b.position.x) {
        let x = cluster[0].position.x;
        let matched = cluster.iter().any(|glyph| {
            let at = spans.partition_point(|&(_, end)| end <= glyph.index);
            spans.get(at).is_some_and(|&(from, _)| from <= glyph.index)
        });
        if matched {
            start.get_or_insert(x);
        } else if let Some(from) = start.take() {
            if from < x {
                intervals.push((from, x));
            }
        }
    }
    if let Some(from) = start {
        if from < line.width {
            intervals.push((from, line.width));
        }
    }
    intervals
}
