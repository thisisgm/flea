use crate::list::pane::Move;

pub(super) fn advance(
    at: usize,
    total: usize,
    columns: usize,
    page: usize,
    step: Move,
    count: usize,
    wrap: bool,
) -> usize {
    let last = total - 1;
    match step {
        Move::Down if wrap => forward(at, last, columns, count),
        Move::Up if wrap => last - forward(last.saturating_sub(at), last, columns, count),
        Move::Up => at.saturating_sub(columns.saturating_mul(count)).min(last),
        Move::Down => at.saturating_add(columns.saturating_mul(count)).min(last),
        Move::PageUp => at.saturating_sub(page.saturating_mul(count)).min(last),
        Move::PageDown => at.saturating_add(page.saturating_mul(count)).min(last),
        Move::Home => 0,
        Move::End => last,
    }
}

fn forward(at: usize, last: usize, stride: usize, count: usize) -> usize {
    let to_edge = last.saturating_sub(at).div_ceil(stride);
    if count <= to_edge {
        return at.saturating_add(stride.saturating_mul(count)).min(last);
    }
    let cycle = last.div_ceil(stride).saturating_add(1);
    let after_wrap = (count - to_edge - 1) % cycle;
    stride.saturating_mul(after_wrap).min(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_counted_direction_preserves_each_wrap_and_the_partial_grid_row() {
        for total in 1..16usize {
            for stride in 1..8 {
                for start in 0..total {
                    let mut down = start;
                    let mut up = start;
                    for count in 1..56 {
                        down = if down == total - 1 {
                            0
                        } else {
                            (down + stride).min(total - 1)
                        };
                        up = if up == 0 {
                            total - 1
                        } else {
                            up.saturating_sub(stride)
                        };
                        assert_eq!(
                            advance(start, total, stride, 0, Move::Down, count, true),
                            down
                        );
                        assert_eq!(advance(start, total, stride, 0, Move::Up, count, true), up);
                    }
                }
            }
        }
    }
}
