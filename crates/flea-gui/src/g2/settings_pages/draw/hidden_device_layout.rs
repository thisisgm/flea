//! Group-level Hidden Drives layout: single-pass reuse, pre-segmented graphemes, and initial fitting.
use super::super::*;
use super::fit::{CaptionMode, KeptSpan};
use gpui::{Font, Window};
use std::collections::HashMap;

#[path = "hidden_device_a11y.rs"]
mod a11y;
#[path = "hidden_device_resolve.rs"]
mod resolve;
#[path = "hidden_device_spill.rs"]
mod spill;

pub(in crate::g2::settings_pages) struct PrecomputedHiddenLayouts {
    width: f32,
    hidden: HashMap<usize, HiddenDeviceLayout>,
    groups: HashMap<usize, super::super::super::view_head::GroupHeadingLayout>,
}

/// Placement of the fitted caption within a two-line Hidden Drives row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptionPlace {
    Line2,
    Line2Indented,
    Line1,
}

/// Precomputed layout for one Hidden Drives row from the group-level pass.
#[derive(Clone, Debug)]
pub(in crate::g2::settings_pages) struct HiddenDeviceLayout {
    pub display_label: String,
    pub(super) label_spans: Vec<KeptSpan>,
    pub fitted_caption: String,
    pub two_line: bool,
    pub action_on_line2: bool,
    pub(super) caption_place: CaptionPlace,
    pub label_min_w: f32,
    pub accessible_drive: String,
    pub accessible_button: String,
}

pub(super) struct HiddenInput {
    pub id: String,
    pub bold: bool,
    pub drive_name: String,
    pub disambiguator: String,
    pub action_text: String,
}

pub(super) struct LayoutMetrics {
    pub width: f32,
    pub pad_x: f32,
    pub mark_slot: f32,
    pub gap: f32,
    pub inner_gap: f32,
    pub name_floor: f32,
    pub min_inline_cap: f32,
    pub line2_room: f32,
    pub btn_pad_x: f32,
}

pub(super) struct Prepped<'a> {
    pub label_gs: Vec<&'a str>,
    pub full_label_w: f32,
    pub cap_ns: &'a str,
    pub cap_mode: CaptionMode,
    pub cap_had_lead: bool,
    pub cap_had_trail: bool,
    pub cap_gs: Vec<&'a str>,
    pub full_cap_w: f32,
    pub cell_room: f32,
    pub inline_room: f32,
    pub line1_room: f32,
    pub line2_cap_room: f32,
    pub line2_place: CaptionPlace,
}

impl Prepped<'_> {
    pub(super) fn fit_cap(
        &self,
        disambiguator: &str,
        room: f32,
        measure_cap: &mut impl FnMut(&str) -> f32,
    ) -> Option<(String, f32)> {
        super::fit::fit_caption_prepped(
            disambiguator,
            self.cap_ns,
            &self.cap_gs,
            self.cap_mode,
            self.full_cap_w,
            room,
            measure_cap,
        )
    }

    pub(super) fn line1_budgets(&self, label_min_w: f32, m: &LayoutMetrics) -> [f32; 3] {
        super::fit::tags::line1_cap_budgets(
            self.line1_room,
            self.full_label_w,
            label_min_w,
            m.inner_gap,
            g::LAYOUT_SLACK,
        )
    }

    pub(super) fn fit_lbl(
        &self,
        item: &HiddenInput,
        room: f32,
        measure_body: &mut impl FnMut(bool, &str) -> f32,
    ) -> (String, Vec<KeptSpan>) {
        let mode = if item.disambiguator.is_empty() {
            super::fit::LabelElide::Middle
        } else {
            super::fit::LabelElide::Prefix
        };
        super::fit::fit_label_prepped(
            mode,
            &item.drive_name,
            &self.label_gs,
            self.full_label_w,
            room,
            &mut |s| measure_body(item.bold, s),
        )
    }
}

impl SettingsView {
    /// Measures active section rows once, skipping Places hidden layouts while Settings Search is open.
    pub(in crate::g2::settings_pages) fn measure_active_rows(
        &self,
        width: f32,
        window: &Window,
    ) -> (
        Vec<usize>,
        Vec<g::GroupLayoutKind>,
        Option<PrecomputedHiddenLayouts>,
    ) {
        if self.panel.searching() {
            return (
                self.panel.lines.clone(),
                self.panel.group_layouts.clone(),
                None,
            );
        }
        let (mut lines, group_kinds, groups) =
            self.measure_with_groups(self.panel.rows.iter().map(|row| (row, None)), width, window);
        let hidden = self.hidden_device_layouts_for_rows(&self.panel.rows, width, window);
        for (&idx, layout) in &hidden {
            if let Some(slot) = lines.get_mut(idx) {
                *slot = if layout.two_line { 2 } else { 1 };
            }
        }
        (
            lines,
            group_kinds,
            Some(PrecomputedHiddenLayouts {
                width,
                hidden,
                groups,
            }),
        )
    }

    /// Reuses precomputed page heading and hidden-device layouts, or computes hidden layouts once for search.
    pub(in crate::g2::settings_pages) fn apply_or_layout_hidden_devices(
        &self,
        lines: &mut [Line<'_>],
        precomputed: Option<PrecomputedHiddenLayouts>,
        width: f32,
        window: &Window,
    ) {
        if !self.panel.searching()
            && let Some(mut pre) = precomputed
            && (pre.width - width).abs() <= 0.5
        {
            for (idx, line) in lines.iter_mut().enumerate() {
                if let Some(layout) = pre.hidden.remove(&idx) {
                    line.hidden = Some(layout);
                }
                if let Some(layout) = pre.groups.remove(&idx) {
                    line.group_layout = Some(layout);
                }
            }
            return;
        }
        self.layout_hidden_devices(lines, width, window);
    }

    pub(in crate::g2::settings_pages) fn layout_hidden_devices(
        &self,
        lines: &mut [Line<'_>],
        width: f32,
        window: &Window,
    ) {
        let pairs: Vec<(&Row, bool)> = lines
            .iter()
            .map(|line| (line.row, line.bold_run().is_some()))
            .collect();
        for (idx, layout) in self.hidden_device_layouts(&pairs, width, window) {
            lines[idx].hidden = Some(layout);
        }
    }

    pub(in crate::g2::settings_pages) fn hidden_device_layouts_for_rows(
        &self,
        rows: &[Row],
        width: f32,
        window: &Window,
    ) -> HashMap<usize, HiddenDeviceLayout> {
        let pairs: Vec<(&Row, bool)> = rows.iter().map(|row| (row, false)).collect();
        self.hidden_device_layouts(&pairs, width, window)
    }

    fn hidden_device_layouts(
        &self,
        rows: &[(&Row, bool)],
        width: f32,
        window: &Window,
    ) -> HashMap<usize, HiddenDeviceLayout> {
        let indices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, (row, _))| (row.kind == Kind::HiddenDevice).then_some(i))
            .collect();
        if indices.is_empty() {
            return HashMap::new();
        }
        let inputs: Vec<HiddenInput> = indices
            .iter()
            .map(|&i| self.hidden_input(rows[i].0, rows[i].1))
            .collect();
        let layouts = self.compute_hidden_layouts(&inputs, width, window);
        indices.into_iter().zip(layouts).collect()
    }

    fn hidden_input(&self, row: &Row, bold: bool) -> HiddenInput {
        let catalog = &self.panel.catalog;
        HiddenInput {
            id: row.id.clone(),
            bold,
            drive_name: row.label.resolve(catalog),
            disambiguator: row.caption.resolve(catalog),
            action_text: row.value.resolve(catalog),
        }
    }

    fn compute_hidden_layouts(
        &self,
        items: &[HiddenInput],
        width: f32,
        window: &Window,
    ) -> Vec<HiddenDeviceLayout> {
        #[cfg(test)]
        self.hidden_layout_passes
            .set(self.hidden_layout_passes.get() + 1);
        let s = self.panel.scale;
        let metrics = LayoutMetrics {
            width,
            pad_x: s.of(PAD_X),
            mark_slot: s.of(MARK_SLOT),
            gap: s.of(GAP),
            inner_gap: s.of(6.),
            name_floor: (f32::from(self.typeface.body) * g::LABEL_FLOOR).ceil(),
            min_inline_cap: (f32::from(self.typeface.caption) * 4.0).ceil(),
            line2_room: (width - s.label_x() - s.of(PAD_X) - g::LAYOUT_SLACK).max(0.),
            btn_pad_x: s.of(crate::controls::BUTTON_PAD),
        };
        let caption_font = &self.typeface.font;
        let bold_font = Font {
            weight: FontWeight::BOLD,
            ..self.typeface.font.clone()
        };
        compute_hidden_layouts_with(
            items,
            &metrics,
            &mut |bold, text| {
                #[cfg(test)]
                self.bump_hidden_shape();
                let font = if bold { &bold_font } else { caption_font };
                super::super::super::view_head::shaped_in(
                    font,
                    text.to_owned(),
                    self.typeface.body,
                    window,
                )
            },
            &mut |text| {
                #[cfg(test)]
                self.bump_hidden_shape();
                super::super::super::view_head::shaped_in(
                    caption_font,
                    text.to_owned(),
                    self.typeface.caption,
                    window,
                )
            },
        )
    }

    #[cfg(test)]
    fn bump_hidden_shape(&self) {
        let (rooms, shapes) = self.hidden_counters.get();
        self.hidden_counters.set((rooms, shapes + 1));
    }
}

pub(super) fn compute_hidden_layouts_with(
    items: &[HiddenInput],
    m: &LayoutMetrics,
    measure_body: &mut impl FnMut(bool, &str) -> f32,
    measure_cap: &mut impl FnMut(&str) -> f32,
) -> Vec<HiddenDeviceLayout> {
    let mut action_widths: HashMap<&str, f32> = HashMap::new();
    let segs = spill::segment_items(items);
    let mut prepped: Vec<Prepped<'_>> = Vec::with_capacity(items.len());
    let mut layouts: Vec<HiddenDeviceLayout> = Vec::with_capacity(items.len());
    let mut base_labels: Vec<(String, Vec<KeptSpan>)> = Vec::with_capacity(items.len());

    for (item, gs_pair) in items.iter().zip(segs) {
        let action_w = *action_widths
            .entry(item.action_text.as_str())
            .or_insert_with(|| measure_cap(&item.action_text).ceil());
        let (p, l, b) = spill::prepare_item(item, gs_pair, action_w, m, measure_body, measure_cap);
        prepped.push(p);
        layouts.push(l);
        base_labels.push(b);
    }

    resolve::resolve_all(
        items,
        &prepped,
        &base_labels,
        &mut layouts,
        m,
        measure_body,
        measure_cap,
    );
    a11y::resolve_accessible_names(items, &mut layouts);
    layouts
}
