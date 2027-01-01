//! Whole-group iterative final-pair distinctness convergence for Hidden Drives rows.
use super::super::fit::{distinct, distinct::CaptionSpec, tags, KeptSpan};
use super::spill::{
    active_components, apply_line1_tag, collision_buckets, drive_name_groups, fit_stacked_caption,
    initial_row_keys, pairs_distinct, refit_label, set_line2_caption,
};
use super::{HiddenDeviceLayout, HiddenInput, LayoutMetrics, Prepped};
use crate::g2::settings_pages::geometry as g;
use std::collections::{HashMap, HashSet};

struct ResolveCtx<'a, F1, F2> {
    items: &'a [HiddenInput],
    prepped: &'a [Prepped<'a>],
    base_labels: &'a [(String, Vec<KeptSpan>)],
    drive_groups: Vec<usize>,
    row_keys: Vec<(String, String)>,
    grapheme_cache: HashMap<&'a str, String>,
    m: &'a LayoutMetrics,
    measure_body: F1,
    measure_cap: F2,
}

/// Converges every colliding hidden-device pair across the entire group until all distinct IDs differ.
pub(super) fn resolve_all<'a>(
    items: &'a [HiddenInput],
    prepped: &'a [Prepped<'a>],
    base_labels: &'a [(String, Vec<KeptSpan>)],
    layouts: &mut [HiddenDeviceLayout],
    m: &'a LayoutMetrics,
    measure_body: &mut impl FnMut(bool, &str) -> f32,
    measure_cap: &mut impl FnMut(&str) -> f32,
) {
    let mut ctx = ResolveCtx {
        items,
        prepped,
        base_labels,
        drive_groups: drive_name_groups(items),
        row_keys: initial_row_keys(layouts),
        grapheme_cache: HashMap::new(),
        m,
        measure_body,
        measure_cap,
    };
    ctx.sync_two_line_siblings(layouts);
    let mut peers: Vec<HashSet<usize>> = vec![HashSet::new(); items.len()];
    let mut converged = false;
    for round in 0..4 {
        let buckets = collision_buckets(ctx.items, &ctx.row_keys);
        if buckets.is_empty() {
            converged = true;
            break;
        }
        for comp in active_components(&buckets, &mut peers) {
            ctx.resolve_component(round, &comp, layouts);
        }
        ctx.sync_two_line_siblings(layouts);
    }
    if !converged {
        ctx.ensure_global_unique(layouts);
    }
}

impl<'a, F1, F2> ResolveCtx<'a, F1, F2>
where
    F1: FnMut(bool, &str) -> f32,
    F2: FnMut(&str) -> f32,
{
    fn put_cap(&mut self, idx: usize, cap: String, layouts: &mut [HiddenDeviceLayout]) {
        if layouts[idx].fitted_caption != cap {
            self.row_keys[idx].1 = tags::fold_caption_key(&cap);
            layouts[idx].fitted_caption = cap;
        }
    }

    fn set_line2(&mut self, idx: usize, cap: String, layouts: &mut [HiddenDeviceLayout]) {
        set_line2_caption(
            &self.items[idx],
            &self.prepped[idx],
            cap,
            &mut layouts[idx],
            &mut self.row_keys[idx],
            &mut self.measure_body,
        );
    }

    fn spill_line1(
        &mut self,
        idx: usize,
        ordinal: usize,
        avoid: &HashSet<&str>,
        layouts: &mut [HiddenDeviceLayout],
    ) {
        apply_line1_tag(
            &self.items[idx],
            &self.prepped[idx],
            ordinal,
            avoid,
            self.m,
            (&mut layouts[idx], &mut self.row_keys[idx]),
            (&mut self.measure_body, &mut self.measure_cap),
        );
    }

    fn promote_captioned(&mut self, idx: usize, layouts: &mut [HiddenDeviceLayout]) {
        let (item, p) = (&self.items[idx], &self.prepped[idx]);
        layouts[idx].two_line = true;
        let budgets = p.line1_budgets(layouts[idx].label_min_w, self.m);
        let (cap, place, lbl_room) = fit_stacked_caption(
            layouts[idx].action_on_line2,
            p.line2_cap_room,
            p.line1_room,
            budgets,
            p.line2_place,
            self.m,
            |room| p.fit_cap(&item.disambiguator, room, &mut self.measure_cap),
        );
        layouts[idx].caption_place = place;
        self.put_cap(idx, cap, layouts);
        refit_label(
            item,
            p,
            lbl_room,
            &mut layouts[idx],
            &mut self.row_keys[idx].0,
            &mut self.measure_body,
        );
    }

    fn promote_captionless(
        &mut self,
        idx: usize,
        cap_peers: &[(&str, &[&'a str])],
        layouts: &mut [HiddenDeviceLayout],
    ) {
        layouts[idx].two_line = true;
        layouts[idx].caption_place = self.prepped[idx].line2_place;
        let base_lbl = &self.base_labels[idx].0;
        if &layouts[idx].display_label != base_lbl {
            self.row_keys[idx].0 = tags::fold_label_key(base_lbl);
            layouts[idx].display_label = base_lbl.clone();
        }
        layouts[idx].label_spans = self.base_labels[idx].1.clone();
        let spec = self.caption_spec(idx);
        let cap = distinct::fit_distinct_caption_prepped(
            spec,
            cap_peers,
            &mut self.grapheme_cache,
            self.prepped[idx].line2_cap_room,
            &mut self.measure_cap,
        )
        .map_or_else(String::new, |(s, _)| s);
        self.put_cap(idx, cap, layouts);
    }

    fn sync_two_line_siblings(&mut self, layouts: &mut [HiddenDeviceLayout]) {
        let two_line_groups: HashSet<usize> = layouts
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                (l.two_line && self.drive_groups[i] != usize::MAX).then_some(self.drive_groups[i])
            })
            .collect();
        if two_line_groups.is_empty() {
            return;
        }
        for i in 0..self.items.len() {
            let gid = self.drive_groups[i];
            if gid != usize::MAX && !layouts[i].two_line && two_line_groups.contains(&gid) {
                self.promote_captioned(i, layouts);
            }
        }
    }

    fn caption_spec(&self, idx: usize) -> CaptionSpec<'a> {
        let p = &self.prepped[idx];
        let empty = self.items[idx].disambiguator.is_empty();
        CaptionSpec {
            ns: if empty { "" } else { p.cap_ns },
            had_lead: !empty && p.cap_had_lead,
            had_trail: !empty && p.cap_had_trail,
            gs: if empty { &p.label_gs } else { &p.cap_gs },
        }
    }

    fn resolve_component(
        &mut self,
        round: usize,
        comp: &[usize],
        layouts: &mut [HiddenDeviceLayout],
    ) {
        if comp.iter().all(|&i| self.items[i].disambiguator.is_empty()) {
            self.resolve_captionless(round, comp, layouts);
            return;
        }
        let cap_peers: Vec<(&str, &[&'a str])> = comp
            .iter()
            .map(|&i| (self.caption_spec(i).ns, self.caption_spec(i).gs))
            .collect();
        let all_inline = comp
            .iter()
            .all(|&i| !self.items[i].disambiguator.is_empty() && !layouts[i].two_line);
        if round == 0 && all_inline && self.try_inline_distinct(comp, &cap_peers, layouts) {
            return;
        }
        for &idx in comp {
            if self.items[idx].disambiguator.is_empty() {
                self.promote_captionless(idx, &cap_peers, layouts);
            } else {
                self.promote_captioned(idx, layouts);
            }
        }
        if !pairs_distinct(comp, &self.row_keys) {
            for &idx in comp {
                let spec = self.caption_spec(idx);
                if let Some((cap, _)) = distinct::fit_distinct_caption_prepped(
                    spec,
                    &cap_peers,
                    &mut self.grapheme_cache,
                    self.prepped[idx].line2_cap_room,
                    &mut self.measure_cap,
                ) {
                    self.set_line2(idx, cap, layouts);
                }
            }
        }
        self.finish_two_line_distinct(comp, &cap_peers, layouts);
    }

    fn resolve_captionless(
        &mut self,
        round: usize,
        comp: &[usize],
        layouts: &mut [HiddenDeviceLayout],
    ) {
        if round == 0
            && comp
                .iter()
                .all(|&i| !layouts[i].two_line || layouts[i].action_on_line2)
        {
            let slices: Vec<&[&'a str]> = comp
                .iter()
                .map(|&i| self.prepped[i].label_gs.as_slice())
                .collect();
            for &idx in comp {
                let p = &self.prepped[idx];
                let (shown, spans) = distinct::fit_distinct_label_prepped(
                    &p.label_gs,
                    &slices,
                    &mut self.grapheme_cache,
                    p.line1_room,
                    p.full_label_w <= p.line1_room,
                    &mut |s| (self.measure_body)(self.items[idx].bold, s),
                );
                if layouts[idx].display_label != shown {
                    self.row_keys[idx].0 = tags::fold_label_key(&shown);
                    layouts[idx].display_label = shown;
                }
                layouts[idx].label_spans = spans;
            }
            if pairs_distinct(comp, &self.row_keys) {
                return;
            }
        }
        let cap_peers: Vec<(&str, &[&'a str])> = comp
            .iter()
            .map(|&i| ("", self.prepped[i].label_gs.as_slice()))
            .collect();
        for &idx in comp {
            self.promote_captionless(idx, &cap_peers, layouts);
        }
        self.finish_two_line_distinct(comp, &cap_peers, layouts);
    }

    fn try_inline_distinct(
        &mut self,
        comp: &[usize],
        cap_peers: &[(&str, &[&'a str])],
        layouts: &mut [HiddenDeviceLayout],
    ) -> bool {
        let mut refitted = Vec::with_capacity(comp.len());
        for &idx in comp {
            let (p, spec) = (&self.prepped[idx], self.caption_spec(idx));
            let Some((cap, cap_w)) = distinct::fit_distinct_caption_prepped(
                spec,
                cap_peers,
                &mut self.grapheme_cache,
                p.inline_room,
                &mut self.measure_cap,
            ) else {
                return false;
            };
            let lbl_room = (p.cell_room - cap_w.ceil() - self.m.inner_gap - g::LAYOUT_SLACK)
                .max(self.m.name_floor);
            let (lbl, spans) = p.fit_lbl(&self.items[idx], lbl_room, &mut self.measure_body);
            let key = (tags::fold_label_key(&lbl), tags::fold_caption_key(&cap));
            refitted.push((lbl, spans, cap, key));
        }
        let unique = refitted
            .iter()
            .map(|(_, _, _, (l, c))| (l.as_str(), c.as_str()))
            .collect::<HashSet<_>>()
            .len()
            == refitted.len();
        if unique {
            for (&idx, (lbl, spans, cap, key)) in comp.iter().zip(refitted) {
                layouts[idx].display_label = lbl;
                layouts[idx].label_spans = spans;
                layouts[idx].fitted_caption = cap;
                self.row_keys[idx] = key;
            }
        }
        unique
    }

    fn finish_two_line_distinct(
        &mut self,
        comp: &[usize],
        cap_peers: &[(&str, &[&'a str])],
        layouts: &mut [HiddenDeviceLayout],
    ) {
        if !pairs_distinct(comp, &self.row_keys) {
            for &idx in comp {
                let spec = self.caption_spec(idx);
                if let Some((cap, _)) = distinct::fit_multispan_caption_prepped(
                    spec,
                    cap_peers,
                    &mut self.grapheme_cache,
                    self.prepped[idx].line2_cap_room,
                    &mut self.measure_cap,
                ) {
                    self.set_line2(idx, cap, layouts);
                }
            }
        }
        if !pairs_distinct(comp, &self.row_keys) {
            let empty = HashSet::new();
            for (pos, &idx) in comp.iter().enumerate() {
                if let Some((cap, _)) = tags::fit_unique_id_caption(
                    &self.items[idx].id,
                    pos + 1,
                    self.prepped[idx].line2_cap_room,
                    &mut self.measure_cap,
                ) {
                    self.set_line2(idx, cap, layouts);
                } else if layouts[idx].action_on_line2 {
                    self.spill_line1(idx, pos + 1, &empty, layouts);
                }
            }
        }
    }

    fn ensure_global_unique(&mut self, layouts: &mut [HiddenDeviceLayout]) {
        if collision_buckets(self.items, &self.row_keys).is_empty() {
            return;
        }
        let mut occupied: HashMap<(String, String), &str> = HashMap::with_capacity(layouts.len());
        for i in 0..layouts.len() {
            if occupied
                .get(&self.row_keys[i])
                .is_none_or(|&owner| owner == self.items[i].id.as_str())
            {
                let key = std::mem::take(&mut self.row_keys[i]);
                occupied.insert(key, self.items[i].id.as_str());
                continue;
            }
            layouts[i].two_line = true;
            let avoid: HashSet<&str> = occupied
                .keys()
                .filter(|(l, _)| l == &self.row_keys[i].0)
                .map(|(_, c)| c.as_str())
                .collect();
            if let Some((cap, _)) = tags::fit_unique_id_caption_avoiding(
                &self.items[i].id,
                i + 1,
                self.prepped[i].line2_cap_room,
                &avoid,
                &mut self.measure_cap,
            ) {
                self.set_line2(i, cap, layouts);
            } else if layouts[i].action_on_line2 {
                let all_caps: HashSet<&str> = occupied.keys().map(|(_, c)| c.as_str()).collect();
                self.spill_line1(i, i + 1, &all_caps, layouts);
            }
            let key = std::mem::take(&mut self.row_keys[i]);
            occupied.insert(key, self.items[i].id.as_str());
        }
    }
}
