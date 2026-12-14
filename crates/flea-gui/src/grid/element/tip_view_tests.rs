//! Grid tooltip placement inside the grid view, issue 665: no edge of the view cuts the plate or its lines.
use super::super::{Rect, Tip};
use super::{
    hovered_tile, prepare, with_window, wrapped_at, Drawn, Metrics, BOARD_VIEW, WIDTH_TOLERANCE_PX,
};
use gpui::{px, Window};

const ISSUE_665_NAME: &str = "Fuctions of Two Variables and Partial Derivatives";

// A tile 147 wide in the given column whose two caption lines end 33 px under its caption top.
fn tile_at(x: f32, caption_y: f32) -> Drawn {
    let caption = Rect {
        x: x + 9.,
        y: caption_y,
        width: 129.,
        height: 33.,
    };
    Drawn {
        cell: Rect {
            x,
            y: caption_y - 151.,
            width: 147.,
            height: 198.,
        },
        caption,
        painted: caption,
        ..hovered_tile()
    }
}

// Every line fits the plate less its gaps, the plate sits in the view, and the lines hold the whole name.
fn assert_whole(tip: &Tip, view: (f32, f32), window: &Window) {
    let metrics = Metrics::board();
    let size = px(metrics.caption);
    let rect = tip.rect;
    assert!(rect.x >= 0., "{rect:?}");
    assert!(rect.y >= 0., "{rect:?}");
    assert!(rect.right() <= view.0, "{rect:?} past {view:?}");
    assert!(rect.bottom() <= view.1, "{rect:?} past {view:?}");
    let inner = rect.width - 2. * metrics.gap;
    for run in &tip.lines {
        assert!(f32::from(run.line().width) <= inner + WIDTH_TOLERANCE_PX);
    }
    let expected: Vec<_> = wrapped_at(&tip.name, size, inner, window)
        .into_iter()
        .map(str::trim_end)
        .filter(|text| !text.is_empty())
        .collect();
    let lengths: Vec<_> = tip.lines.iter().map(|run| run.line().len).collect();
    let widths: Vec<_> = expected.iter().map(|text| text.len()).collect();
    assert_eq!(lengths, widths);
    let ink = |text: &str| text.replace(char::is_whitespace, "");
    assert_eq!(ink(&expected.concat()), ink(&tip.name));
    for word in tip.name.split_whitespace() {
        assert!(expected.iter().any(|line| line.contains(word)), "{word:?}");
    }
}

// The issue 665 name's tip for a tile in a view, with the board's metrics and font.
fn tip_for(kept: Option<Tip>, tile: &Drawn, view: (f32, f32), window: &Window) -> Tip {
    let (metrics, font) = (Metrics::board(), gpui::font("JetBrains Mono"));
    prepare(kept, tile, ISSUE_665_NAME, &metrics, view, &font, window)
}

#[test]
fn grid_tip_issue_665_first_column_stays_whole() {
    with_window(|window| {
        let metrics = Metrics::board();
        let tile = tile_at(metrics.gap, 200.);
        let tip = tip_for(None, &tile, BOARD_VIEW, window);
        assert!(tip.lines.len() > 1);
        assert_eq!(tip.rect.width, metrics.min_cell * 2.);
        assert_eq!(tip.rect.x, metrics.gap);
        assert_eq!(tip.rect.y, tile.painted.bottom() + metrics.hairline);
        assert_whole(&tip, BOARD_VIEW, window);
    });
}

#[test]
fn grid_tip_last_column_stays_in_view() {
    with_window(|window| {
        let gap = Metrics::board().gap;
        let tile = tile_at(BOARD_VIEW.0 - gap - 147., 200.);
        let tip = tip_for(None, &tile, BOARD_VIEW, window);
        assert_eq!(tip.rect.right(), BOARD_VIEW.0 - gap);
        assert_whole(&tip, BOARD_VIEW, window);
    });
}

#[test]
fn grid_tip_middle_column_stays_centred() {
    with_window(|window| {
        let tile = tile_at(Metrics::board().gap + 2. * 147., 200.);
        let tip = tip_for(None, &tile, BOARD_VIEW, window);
        let centre = tile.cell.x + ((tile.cell.width - tip.rect.width) / 2.).round();
        assert_eq!(tip.rect.x, centre);
        assert_whole(&tip, BOARD_VIEW, window);
    });
}

#[test]
fn grid_tip_bottom_row_turns_above_the_label() {
    with_window(|window| {
        let metrics = Metrics::board();
        let tile = tile_at(metrics.gap, BOARD_VIEW.1 - 40.);
        let tip = tip_for(None, &tile, BOARD_VIEW, window);
        let below = tile.painted.bottom() + metrics.hairline;
        assert!(below + tip.rect.height > BOARD_VIEW.1);
        assert_eq!(tip.rect.bottom(), tile.painted.y - metrics.hairline);
        assert_whole(&tip, BOARD_VIEW, window);
        let short = (BOARD_VIEW.0, 30.);
        let tip = tip_for(None, &tile_at(metrics.gap, 10.), short, window);
        assert_eq!(tip.rect.y, 0.);
    });
}

#[test]
fn grid_tip_narrow_view_rewraps_on_width_change() {
    with_window(|window| {
        let gap = Metrics::board().gap;
        let tile = tile_at(gap, 200.);
        let narrow = (200., BOARD_VIEW.1);
        let wide = tip_for(None, &tile, BOARD_VIEW, window);
        let wide_lines = wide.lines.len();
        let kept = tip_for(Some(wide), &tile, narrow, window);
        let fresh = tip_for(None, &tile, narrow, window);
        assert!(kept.rect.width <= narrow.0 - 2. * gap);
        assert!(kept.lines.len() > wide_lines);
        assert_eq!(kept.rect, fresh.rect);
        assert_eq!(kept.lines.len(), fresh.lines.len());
        assert_whole(&kept, narrow, window);
        let back = tip_for(Some(kept), &tile, BOARD_VIEW, window);
        assert_eq!(back.lines.len(), wide_lines);
        assert_whole(&back, BOARD_VIEW, window);
        let tiny = (30., BOARD_VIEW.1);
        let tip = tip_for(None, &tile, tiny, window);
        assert!(tip.rect.x >= 0., "{:?}", tip.rect);
        assert!(tip.rect.right() <= tiny.0, "{:?}", tip.rect);
    });
}
