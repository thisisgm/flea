use super::cell_count;
use std::borrow::Cow;

/// The largest cell budget whose elision `fits` once shaped, searched from the cell recipe's own budget, so glyph widths decide where the cells only guess.
pub fn fit_budget(budget: usize, total: usize, mut fits: impl FnMut(usize) -> bool) -> usize {
    let budget = budget.min(total);
    // The whole name draws no ellipsis, so it can fit where one cell less does not.
    if budget < total && fits(total) {
        return total;
    }
    let (mut low, mut high) = if fits(budget) {
        if budget == total || !fits(budget + 1) {
            return budget;
        }
        (budget + 1, total)
    } else if budget == 0 {
        return 0;
    } else {
        (0, budget - 1)
    };
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if fits(mid) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

// Shaped advances sum in f32, so a name exactly its cells wide may read a hair over them.
pub(crate) const FIT_SLACK: f32 = 0.01;

/// A name elided by `elide` at the largest budget whose shaped `width` fits the cells' pixels, so a CJK name is not cut early and a wide script never runs past its cells; no width or advance keeps the cell budget.
pub fn fitted<'a, T>(
    name: &str,
    budget: usize,
    advance: f32,
    width: Option<&dyn Fn(&str) -> f32>,
    elide: impl Fn(usize) -> (Cow<'a, str>, T),
) -> (Cow<'a, str>, T) {
    let room = budget as f32 * advance;
    let budget = match width.filter(|_| advance > 0.) {
        Some(width) => fit_budget(budget, cell_count(name), |cells| {
            width(&elide(cells).0) <= room + FIT_SLACK
        }),
        None => budget,
    };
    elide(budget)
}

/// Keep each measured shape for this fit, including when two budgets draw the same text.
pub(crate) fn fitted_shaped<'a, T, S>(
    name: &str,
    budget: usize,
    advance: f32,
    elide: impl Fn(usize) -> (Cow<'a, str>, T),
    shape: impl Fn(&str) -> (f32, S),
) -> (Cow<'a, str>, T, S) {
    if advance <= 0. || advance.is_nan() {
        let (label, meta) = elide(budget);
        let (_, shaped) = shape(&label);
        return (label, meta, shaped);
    }
    let total = cell_count(name);
    let (label, meta) = elide(total);
    let (width, shaped) = shape(&label);
    let room = budget as f32 * advance + FIT_SLACK;
    if total == 0 || width <= room {
        return (label, meta, shaped);
    }

    // Only names that need more probes allocate a probe table.
    let mut probes = vec![(label, width, shaped)];
    let mut probe = |label: Cow<'a, str>| {
        if let Some(index) = probes.iter().position(|(text, _, _)| *text == label) {
            return (index, probes[index].1 <= room);
        }
        let (width, shaped) = shape(&label);
        let index = probes.len();
        probes.push((label, width, shaped));
        (index, width <= room)
    };
    let mut winner = None;
    let picked = fit_budget(budget, total, |cells| {
        if cells == total {
            return false;
        }
        let (label, meta) = elide(cells);
        let (index, fits) = probe(label);
        if fits || cells == 0 {
            winner = Some((index, meta));
        }
        fits
    });
    // When every probe misses, the search can land on zero without testing it.
    let (index, meta) = winner.unwrap_or_else(|| {
        let (label, meta) = elide(picked);
        (probe(label).0, meta)
    });
    let (label, _, shaped) = probes.swap_remove(index);
    (label, meta, shaped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn shaped_fit_keeps_the_original_budget_and_measures_each_string_once() {
        // Adjacent budgets can draw the same graphemes but keep different match metadata.
        let labels = ["...", "a", "a", "ab", "ab", "abc", "abcdef"];
        let elide = |cells: usize| (Cow::Borrowed(labels[cells.min(6)]), cells);
        for mask in 0..(1 << labels.len()) {
            for budget in 0..=8 {
                for advance in [0., f32::NAN, 1., f32::INFINITY] {
                    let width = |label: &str| {
                        let index = labels.iter().position(|text| *text == label).unwrap();
                        if mask & (1 << index) == 0 {
                            0.
                        } else {
                            f32::INFINITY
                        }
                    };
                    let expected = fitted("abcdef", budget, advance, Some(&width), elide);
                    let calls = RefCell::new(Vec::new());
                    let (label, cells, shaped) =
                        fitted_shaped("abcdef", budget, advance, elide, |label| {
                            assert!(!calls.borrow().iter().any(|text| text == label));
                            calls.borrow_mut().push(label.to_owned());
                            (width(label), label.to_owned())
                        });
                    assert_eq!(label, shaped);
                    assert_eq!((label, cells), expected);
                }
            }
        }
    }
}
