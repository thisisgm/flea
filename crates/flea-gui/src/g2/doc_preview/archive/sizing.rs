use super::{archive, ArchiveView, Meta, Metrics};

// Logical pixels and approximate glyph advances for Quick Look's compact archive card.
const WIDTH_MIN: f32 = 440.;
const WIDTH_MAX: f32 = 760.;
const HEIGHT_MIN: f32 = 200.;
const LABEL_PADDING: f32 = 24.;
const COLUMN_HEAD_INSETS: f32 = 2.;
const HEADER_LINE_HEIGHT: f32 = 1.3;
const ASCII_ADVANCE: f32 = 0.65;
const WIDE_ADVANCE: f32 = 1.15;

fn quick_look_size(meta: &Meta, m: &Metrics) -> Option<(f64, f64)> {
    if meta.failed {
        return None;
    }
    let head = 2. * m.inset + HEADER_LINE_HEIGHT * f32::from(m.name + m.caption) + 2. * m.gap;
    let overflow = archive::more(meta, meta.names.len()) > 0;
    let height = head + (meta.names.len() + usize::from(overflow)) as f32 * m.row;
    let widest = meta.names.iter().fold(0_f32, |widest, (name, _)| {
        let advance = name
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    ASCII_ADVANCE
                } else {
                    WIDE_ADVANCE
                }
            })
            .sum::<f32>();
        widest.max(advance)
    });
    let width = LABEL_PADDING + widest * f32::from(m.caption);
    Some((
        f64::from(width.clamp(WIDTH_MIN, WIDTH_MAX)),
        f64::from(height.max(HEIGHT_MIN)),
    ))
}

impl ArchiveView {
    pub(crate) fn quick_look_size(&self) -> Option<(f64, f64)> {
        quick_look_size(self.meta.as_ref()?, &self.metrics)
    }

    /// The rows the frame can fill after accounting for the header and any overflow line.
    pub fn shown(&self, height: f32) -> usize {
        let m = &self.metrics;
        let head = if self.column {
            COLUMN_HEAD_INSETS * m.inset
        } else {
            m.inset + f32::from(m.name + m.caption) * HEADER_LINE_HEIGHT + 2. * m.gap
        };
        let room = f64::from((height - head).max(0.));
        let row = f64::from(m.row);
        let reserved = archive::shown(room, row);
        let full = (room / row.max(1.)).floor() as usize;
        if !self.column
            && self
                .meta
                .as_ref()
                .is_some_and(|meta| archive::more(meta, full) == 0)
        {
            full
        } else {
            reserved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    fn metrics() -> Metrics {
        Metrics {
            inset: 14.,
            gap: 9.,
            row: 22.,
            glyph: 12.,
            font: crate::list::bench::bench_typeface().font,
            name: px(14.),
            caption: px(12.),
            more_opacity: 0.6,
        }
    }

    #[test]
    fn compact_archive_size_ignores_failed_metadata_and_clamps_both_floors() {
        let m = metrics();
        let mut meta = Meta {
            failed: true,
            ..Meta::default()
        };
        assert_eq!(quick_look_size(&meta, &m), None);
        meta.failed = false;
        meta.entries = 1;
        meta.names.push(("short".into(), false));
        assert_eq!(quick_look_size(&meta, &m), Some((440., 200.)));
        meta.names[0].0 = "\u{754c}".repeat(80);
        assert_eq!(quick_look_size(&meta, &m), Some((760., 200.)));
        meta.names[0].0 = "a".repeat(80);
        assert!(quick_look_size(&meta, &m).unwrap().0 < 760.);
    }

    #[test]
    fn compact_archive_only_adds_an_overflow_row_for_truncated_entries() {
        let m = metrics();
        let mut meta = Meta {
            entries: 8,
            names: vec![("name".into(), false); 8],
            ..Meta::default()
        };
        let complete = quick_look_size(&meta, &m).unwrap();
        meta.entries += 1;
        let truncated = quick_look_size(&meta, &m).unwrap();
        assert_eq!(truncated.0, complete.0);
        assert!((truncated.1 - complete.1 - f64::from(m.row)).abs() < 0.001);
    }

    #[test]
    fn shown_reserves_an_overflow_row_for_truncation_and_the_column() {
        use super::super::Palette;
        use crate::{palette::Theme, row::marks::Mark};

        let theme = Theme::default();
        let palette = Palette {
            background: theme.surface,
            foreground: theme.foreground,
            muted: theme.muted,
            muted_frame: theme.muted_frame,
        };
        let mark = Mark::File.svg();
        let mut view = ArchiveView::new(palette, metrics(), mark.clone(), mark, Mark::Folder.svg());
        view.meta = Some(Meta {
            entries: 3,
            names: vec![("name".into(), false); 3],
            ..Meta::default()
        });

        // 132 after a 65.8 px header leaves room for exactly three rows.
        assert_eq!(view.shown(132.), 3, "the complete index fills the card");
        view.meta.as_mut().unwrap().entries = 4;
        assert_eq!(view.shown(132.), 2, "the truncated index reserves a row");

        view.meta.as_mut().unwrap().entries = 3;
        view.column = true;
        let room = 66.;
        assert_eq!(
            view.shown(94.),
            archive::shown(room, f64::from(view.metrics.row)),
            "the column always reserves a row"
        );
    }
}
