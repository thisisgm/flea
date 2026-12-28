//! The main toolbar fits the current folder in the space left by the controls.
use super::{crumbs, Crumb, Fit, Strip};
use crate::path::{
    crumbs::{alias_at, Alias},
    paint::{Paint, Size},
    view::Inputs,
};
use gpui::Window;
use unicode_segmentation::UnicodeSegmentation;

impl Strip {
    pub(in crate::path) fn fit_toolbar(
        &mut self,
        inputs: &Inputs,
        room: f32,
        paint: &mut Paint,
        window: &Window,
    ) {
        let path = &inputs.paths[0];
        let home = &inputs.home;
        let covered = !inputs.cover.is_empty();
        let plain = inputs.address_path && !covered;
        let alias = if covered {
            Some(Alias {
                path: path.to_string(),
                label: inputs.cover.to_string(),
                ..Alias::default()
            })
        } else {
            alias_at(path, &inputs.aliases)
        };
        let fit = Fit::Toolbar {
            room,
            face: paint.typeface.clone(),
            plain,
        };
        self.refit(path, home, alias.as_ref(), fit, || {
            let mut measure = |text: &str| {
                f32::from(paint.shape(text, Size::Caption, false, window).line().width)
            };
            if plain {
                let mut leaf = Self::plain_path(path, home);
                if measure(&leaf.text) > room {
                    let name = leaf.text.rsplit('/').next().unwrap_or_default();
                    let width = measure(name);
                    if width <= room && width + measure("…") > room {
                        leaf.text = name.to_owned();
                    } else {
                        shorten(&mut leaf.text, room, true, &mut measure);
                    }
                }
                vec![leaf]
            } else {
                fit_ancestors(crumbs(path, home, alias.as_ref()), room, &mut measure)
            }
        });
    }
}

fn fit_ancestors(
    mut list: Vec<Crumb>,
    room: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Vec<Crumb> {
    let Some(mut leaf) = list.pop() else {
        return list;
    };
    let mut left = room - measure(&leaf.text);
    if left < 0. {
        shorten(&mut leaf.text, room, false, measure);
        return vec![leaf];
    }
    let mut full = 0.;
    if list.iter().all(|part| {
        full += measure(&part.text);
        full <= left
    }) {
        list.push(leaf);
        return list;
    }
    // Keep whole targets only. The collapsed marker never opens a hidden parent.
    let marker = if measure("…/") <= left {
        "…/"
    } else if measure("…") <= left {
        "…"
    } else {
        return vec![leaf];
    };
    left -= measure(marker);
    // Preserve the root and nearest parent first, then restore ancestors in walking order.
    let mut take = |part: &Crumb| {
        let width = measure(&part.text);
        if width > left {
            return false;
        }
        left -= width;
        true
    };
    let mut prefix = usize::from(list.first().is_some_and(&mut take));
    let parent = if list.len() > prefix && list.last().is_some_and(&mut take) {
        list.pop()
    } else {
        None
    };
    while list.get(prefix).is_some_and(&mut take) {
        prefix += 1;
    }
    list.truncate(prefix);
    list.push(Crumb {
        text: marker.into(),
        elided: true,
        ..Default::default()
    });
    list.extend(parent);
    list.push(leaf);
    list
}

// Fit the path tail or both ends of an oversized leaf without splitting graphemes.
fn shorten(text: &mut String, room: f32, tail_only: bool, measure: &mut impl FnMut(&str) -> f32) {
    let mut edges: Vec<_> = text.grapheme_indices(true).map(|(at, _)| at).collect();
    edges.push(text.len());
    let mut best = String::new();
    let (mut lo, mut hi) = (0, edges.len() - 1);
    while lo < hi {
        let keep = (lo + hi) / 2;
        let head = if tail_only { 0 } else { keep.div_ceil(2) };
        let tail = edges.len() - 1 - (keep - head);
        let candidate = format!("{}…{}", &text[..edges[head]], &text[edges[tail]..]);
        if measure(&candidate) <= room {
            best = candidate;
            lo = keep + 1;
        } else {
            hi = keep;
        }
    }
    *text = best;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(text: &str) -> f32 {
        text.graphemes(true)
            .map(|g| if g == "界" { 2. } else { 1. })
            .sum()
    }

    #[test]
    fn narrow_toolbar_reserves_the_leaf_before_the_root_or_parent() {
        let path = "/work/u/Documents/Studio";
        for (room, expected) in [
            (18., "~/Documents/Studio"),
            (10., "~/…/Studio"),
            (8., "…/Studio"),
            (7., "…Studio"),
            (6., "Studio"),
            (5., "St…io"),
            (1., "…"),
            (0., ""),
        ] {
            let shown = fit_ancestors(crumbs(path, "/work/u", None), room, &mut width);
            let text: String = shown.iter().map(|c| c.text.as_str()).collect();
            assert_eq!(text, expected);
            let leaf = shown.last().unwrap();
            assert!(leaf.last && !leaf.parent());
            assert_eq!(leaf.path, path);
        }
    }

    #[test]
    fn narrow_toolbar_measures_wide_glyphs_and_keeps_combining_sequences_intact() {
        let path = "/dir/e\u{301}界abcdefgh界";
        let shown = fit_ancestors(crumbs(path, "", None), 6., &mut width);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].text, "e\u{301}界…界");
        assert_eq!(shown[0].path, path);
        let mut plain = path.to_owned();
        shorten(&mut plain, 6., true, &mut width);
        assert_eq!(plain, "…fgh界");
    }
}
