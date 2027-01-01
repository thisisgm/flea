//! Collision graph helpers, pre-pass grapheme caching, and line-1 caption spill fitting.
use super::super::fit::{self, tags, CaptionMode, KeptSpan, LabelElide};
use super::{CaptionPlace, HiddenDeviceLayout, HiddenInput, LayoutMetrics, Prepped};
use crate::g2::settings_pages::geometry as g;
use std::collections::{HashMap, HashSet, VecDeque};
use unicode_segmentation::UnicodeSegmentation;

fn pick(cond: bool, yes: f32, no: f32) -> f32 {
    if cond {
        yes
    } else {
        no
    }
}

/// Pre-segments all label and caption graphemes without eagerly folding non-ASCII scalars.
pub(super) fn segment_items(items: &[HiddenInput]) -> Vec<(Vec<&str>, Vec<&str>)> {
    items
        .iter()
        .map(|item| {
            let lgs: Vec<&str> = item.drive_name.graphemes(true).collect();
            let cgs = if item.disambiguator.is_empty() {
                Vec::new()
            } else {
                let (_, body, _, _, _) = fit::caption_parts(&item.disambiguator);
                body.graphemes(true).collect()
            };
            (lgs, cgs)
        })
        .collect()
}

/// Computes initial per-row layout, prepped geometry, and base label spans for one item.
pub(super) fn prepare_item<'a>(
    item: &'a HiddenInput,
    (label_gs, cap_gs): (Vec<&'a str>, Vec<&'a str>),
    action_w: f32,
    m: &LayoutMetrics,
    measure_body: &mut impl FnMut(bool, &str) -> f32,
    measure_cap: &mut impl FnMut(&str) -> f32,
) -> (Prepped<'a>, HiddenDeviceLayout, (String, Vec<KeptSpan>)) {
    let show_w = (action_w + 2. * m.btn_pad_x).max(crate::controls::HIT_MIN);
    let cell_room =
        (m.width - 2. * m.pad_x - m.mark_slot - 2. * m.gap - show_w - 2. * g::LAYOUT_SLACK).max(0.);
    let full_line1_room = (m.width - 2. * m.pad_x - m.mark_slot - m.gap - g::LAYOUT_SLACK).max(0.);
    let indented_cap_room = (m.line2_room - show_w - m.inner_gap - g::LAYOUT_SLACK).max(0.);
    let full_cap_room = (m.width - 2. * m.pad_x - show_w - m.inner_gap - g::LAYOUT_SLACK).max(0.);
    let stacked_indent = indented_cap_room >= m.min_inline_cap;
    let line2_place = if stacked_indent {
        CaptionPlace::Line2Indented
    } else {
        CaptionPlace::Line2
    };
    let stacked_cap_room = pick(stacked_indent, indented_cap_room, full_cap_room);
    let inline_room = (cell_room - m.name_floor - m.inner_gap - g::LAYOUT_SLACK).max(0.);
    let full_label_w = measure_body(item.bold, &item.drive_name);
    let (mut cap_ns, mut cap_mode, mut cap_had_lead, mut cap_had_trail) =
        ("", CaptionMode::Middle, false, false);
    let mut full_cap_w = 0.;
    if !item.disambiguator.is_empty() {
        let (ns, _, mode, lead, trail) = fit::caption_parts(&item.disambiguator);
        cap_ns = ns;
        cap_mode = mode;
        cap_had_lead = lead;
        cap_had_trail = trail;
        full_cap_w = measure_cap(&format!("({})", item.disambiguator));
    }
    let label_min_w = pick(full_label_w > 0., full_label_w.ceil().min(m.name_floor), 0.);
    let mut action_on_line2 =
        !item.drive_name.is_empty() && full_label_w > cell_room && cell_room < m.name_floor;
    let mut fit_cap_opt = |room: f32| {
        fit::fit_caption_prepped(
            &item.disambiguator,
            cap_ns,
            &cap_gs,
            cap_mode,
            full_cap_w,
            room,
            measure_cap,
        )
    };
    let mode = if item.disambiguator.is_empty() {
        LabelElide::Middle
    } else {
        LabelElide::Prefix
    };
    let mut fit_lbl = |room: f32| {
        fit::fit_label_prepped(
            mode,
            &item.drive_name,
            &label_gs,
            full_label_w,
            room,
            &mut |s| measure_body(item.bold, s),
        )
    };
    let budgets = tags::line1_cap_budgets(
        full_line1_room,
        full_label_w,
        label_min_w,
        m.inner_gap,
        g::LAYOUT_SLACK,
    );
    let init_l1 = pick(action_on_line2, full_line1_room, cell_room);
    let init_cap = pick(action_on_line2, stacked_cap_room, m.line2_room);
    let (mut two_line, mut fitted, mut caption_place, lbl_room) = if item.disambiguator.is_empty() {
        (action_on_line2, String::new(), line2_place, init_l1)
    } else {
        let inline_fit = if action_on_line2 {
            None
        } else if inline_room > 0. && full_cap_w <= inline_room {
            Some((format!("({})", item.disambiguator), full_cap_w))
        } else if inline_room >= m.min_inline_cap {
            fit_cap_opt(inline_room)
        } else {
            None
        };
        if let Some((cap, cap_w)) = inline_fit {
            let r = (cell_room - cap_w.ceil() - m.inner_gap - g::LAYOUT_SLACK).max(m.name_floor);
            (false, cap, line2_place, r)
        } else {
            let (cap, place, r) = fit_stacked_caption(
                action_on_line2,
                init_cap,
                init_l1,
                budgets,
                line2_place,
                m,
                &mut fit_cap_opt,
            );
            (true, cap, place, r)
        }
    };
    let (mut shown, mut spans) = fit_lbl(lbl_room);
    if !action_on_line2 && !item.drive_name.is_empty() && spans.is_empty() {
        action_on_line2 = true;
        two_line = true;
        let r = if !item.disambiguator.is_empty() {
            let (cap, place, r) = fit_stacked_caption(
                true,
                stacked_cap_room,
                full_line1_room,
                budgets,
                line2_place,
                m,
                &mut fit_cap_opt,
            );
            fitted = cap;
            caption_place = place;
            r
        } else {
            full_line1_room
        };
        (shown, spans) = fit_lbl(r);
    }
    let base_label = if item.disambiguator.is_empty() || two_line {
        (shown.clone(), spans.clone())
    } else {
        (String::new(), Vec::new())
    };
    let layout = HiddenDeviceLayout {
        display_label: shown,
        label_spans: spans,
        fitted_caption: fitted,
        two_line,
        action_on_line2,
        caption_place,
        label_min_w,
        accessible_drive: String::new(),
        accessible_button: String::new(),
    };
    let prepped = Prepped {
        label_gs,
        full_label_w,
        cap_ns,
        cap_mode,
        cap_had_lead,
        cap_had_trail,
        cap_gs,
        full_cap_w,
        cell_room,
        inline_room,
        line1_room: pick(action_on_line2, full_line1_room, cell_room),
        line2_cap_room: pick(action_on_line2, stacked_cap_room, m.line2_room),
        line2_place,
    };
    (prepped, layout, base_label)
}

pub(super) fn drive_name_groups(items: &[HiddenInput]) -> Vec<usize> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut raw: HashMap<&str, usize> = HashMap::new();
    items
        .iter()
        .map(|item| {
            if item.disambiguator.is_empty() {
                return usize::MAX;
            }
            if let Some(&gid) = raw.get(item.drive_name.as_str()) {
                return gid;
            }
            let next = seen.len();
            let gid = *seen.entry(tags::fold_str(&item.drive_name)).or_insert(next);
            raw.insert(item.drive_name.as_str(), gid);
            gid
        })
        .collect()
}

pub(super) fn initial_row_keys(layouts: &[HiddenDeviceLayout]) -> Vec<(String, String)> {
    layouts
        .iter()
        .map(|l| {
            (
                tags::fold_label_key(&l.display_label),
                tags::fold_caption_key(&l.fitted_caption),
            )
        })
        .collect()
}

pub(super) fn collision_buckets(
    items: &[HiddenInput],
    row_keys: &[(String, String)],
) -> Vec<Vec<usize>> {
    let mut groups: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (i, (lbl, cap)) in row_keys.iter().enumerate() {
        groups
            .entry((lbl.as_str(), cap.as_str()))
            .or_default()
            .push(i);
    }
    let mut out: Vec<Vec<usize>> = groups
        .into_values()
        .filter(|b| b.len() >= 2 && b.iter().any(|&i| items[i].id != items[b[0]].id))
        .collect();
    out.sort_by_key(|b| b[0]);
    out
}

pub(super) fn pairs_distinct(indices: &[usize], row_keys: &[(String, String)]) -> bool {
    let mut seen: HashSet<(&str, &str)> = HashSet::with_capacity(indices.len());
    indices
        .iter()
        .all(|&i| seen.insert((row_keys[i].0.as_str(), row_keys[i].1.as_str())))
}

pub(super) fn active_components(
    buckets: &[Vec<usize>],
    peers: &mut [HashSet<usize>],
) -> Vec<Vec<usize>> {
    for bucket in buckets {
        for &a in bucket {
            for &b in bucket {
                if a != b {
                    peers[a].insert(b);
                }
            }
        }
    }
    let mut visited: HashSet<usize> = HashSet::new();
    let mut comps = Vec::new();
    for bucket in buckets {
        for &seed in bucket {
            if !visited.insert(seed) {
                continue;
            }
            let mut comp = Vec::new();
            let mut queue = VecDeque::from([seed]);
            while let Some(u) = queue.pop_front() {
                comp.push(u);
                for &v in &peers[u] {
                    if visited.insert(v) {
                        queue.push_back(v);
                    }
                }
            }
            comp.sort_unstable();
            comps.push(comp);
        }
    }
    comps
}

pub(super) fn line1_label_room(line1_room: f32, cap_w: f32, m: &LayoutMetrics) -> f32 {
    (line1_room - cap_w.ceil() - m.inner_gap - g::LAYOUT_SLACK).max(0.)
}

pub(super) fn refit_label(
    item: &HiddenInput,
    p: &Prepped<'_>,
    room: f32,
    layout: &mut HiddenDeviceLayout,
    lbl_key: &mut String,
    measure_body: &mut impl FnMut(bool, &str) -> f32,
) {
    let (lbl, spans) = p.fit_lbl(item, room, measure_body);
    if layout.display_label != lbl {
        *lbl_key = tags::fold_label_key(&lbl);
        layout.display_label = lbl;
    }
    layout.label_spans = spans;
}

pub(super) fn set_line2_caption(
    item: &HiddenInput,
    p: &Prepped<'_>,
    cap: String,
    layout: &mut HiddenDeviceLayout,
    row_key: &mut (String, String),
    measure_body: &mut impl FnMut(bool, &str) -> f32,
) {
    if layout.caption_place == CaptionPlace::Line1 {
        layout.caption_place = p.line2_place;
        refit_label(item, p, p.line1_room, layout, &mut row_key.0, measure_body);
    }
    if layout.fitted_caption != cap {
        row_key.1 = tags::fold_caption_key(&cap);
        layout.fitted_caption = cap;
    }
}

/// Fits a two-line caption on line 2 when `cap_room` permits, else spills onto spare line-1 space.
pub(super) fn fit_stacked_caption(
    on_l2: bool,
    cap_room: f32,
    l1_room: f32,
    budgets: [f32; 3],
    l2_place: CaptionPlace,
    m: &LayoutMetrics,
    mut fit_cap: impl FnMut(f32) -> Option<(String, f32)>,
) -> (String, CaptionPlace, f32) {
    if let Some((s, _)) = fit_cap(cap_room) {
        return (s, l2_place, l1_room);
    }
    if on_l2 && let Some((s, w)) = tags::try_line1_budgets(budgets, &mut fit_cap) {
        return (s, CaptionPlace::Line1, line1_label_room(l1_room, w, m));
    }
    (String::new(), l2_place, l1_room)
}

/// Places a compact unique ID tag on spare line-1 space when `line2_cap_room` cannot fit any tag.
pub(super) fn apply_line1_tag(
    item: &HiddenInput,
    p: &Prepped<'_>,
    ordinal: usize,
    avoid: &HashSet<&str>,
    m: &LayoutMetrics,
    target: (&mut HiddenDeviceLayout, &mut (String, String)),
    measure: (
        &mut impl FnMut(bool, &str) -> f32,
        &mut impl FnMut(&str) -> f32,
    ),
) -> bool {
    let (layout, row_key) = target;
    let (measure_body, measure_cap) = measure;
    let budgets = p.line1_budgets(layout.label_min_w, m);
    let Some((cap, cap_w)) = tags::try_line1_budgets(budgets, |b| {
        tags::fit_unique_id_caption_avoiding(&item.id, ordinal, b, avoid, measure_cap)
    }) else {
        return false;
    };
    let lbl_room = line1_label_room(p.line1_room, cap_w, m);
    layout.caption_place = CaptionPlace::Line1;
    if layout.fitted_caption != cap {
        row_key.1 = tags::fold_caption_key(&cap);
        layout.fitted_caption = cap;
    }
    refit_label(item, p, lbl_room, layout, &mut row_key.0, measure_body);
    true
}
