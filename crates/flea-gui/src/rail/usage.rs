//! Storage usage bar geometry and painting for mounted drive rows.
use super::*;
use crate::g2::rail_places::content::DrawnRow;
use flea::ui_logic_device_rail::usage::DriveUsage;
use flea::ui_logic_rail_places::rail::{Group, Kind};

pub(crate) const TRACK_ALPHA: f32 = 0.42;

/// Opt-in visibility for mounted drive usage bars (places.driveUsage, off by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriveUsageMode {
    #[default]
    Hidden,
    Shown,
}

/// Fill colour role for the usage bar: theme accent below 90%, surface error/warning at >= 90%.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTone {
    Accent,
    Warning,
}

/// Placement of the percentage caption relative to the usage bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UsageLabelSlot {
    /// Percentage sits in the row trailing detail slot; bar sits beneath the label.
    Inline,
    /// Drive size occupies the trailing detail slot; bar and percentage share a second line below it.
    BelowSize,
}

/// Prepared usage bar geometry for one mounted drive row in window coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidUsage {
    pub bar_rect: Rect,
    pub fill_width: f32,
    pub percent: u8,
    pub tone: UsageTone,
    pub label: String,
    pub label_rect: Option<Rect>,
}

impl LaidUsage {
    pub(super) fn shift(&mut self, dx: f32, dy: f32) {
        self.bar_rect.x += dx;
        self.bar_rect.y += dy;
        if let Some(rect) = &mut self.label_rect {
            rect.x += dx;
            rect.y += dy;
        }
    }
}

pub(super) struct FitContext<'a> {
    pub metrics: &'a RailMetrics,
    pub base: f32,
    pub rail_width: f32,
    pub detail_face: &'a Typeface,
    pub model: &'a RowsModel,
}

fn bar_height(base: f32) -> f32 {
    let scale = base / BODY;
    (3. * scale).round().max(3.)
}

pub(super) fn active(model: &RowsModel, row: &DrawnRow) -> Option<DriveUsage> {
    if model.drive_usage != DriveUsageMode::Shown {
        return None;
    }
    if row.group != Group::Device
        || row.mounted != Some(true)
        || !matches!(row.kind, Kind::Disk | Kind::Volume)
    {
        return None;
    }
    row.usage
}

fn bar_room(ctx: &FitContext<'_>, row: &DrawnRow, window: &Window, cache: &mut text::Cache) -> f32 {
    let detail_right = ctx.rail_width - ctx.metrics.pad - ctx.metrics.slot - ctx.metrics.gap;
    let label_left = ctx.metrics.pad + ctx.metrics.icon + ctx.metrics.gap;
    let pct_width = if row.usage_label.is_empty() {
        0.
    } else {
        cache
            .get(
                &row.usage_label,
                ctx.detail_face.caption,
                ctx.rail_width,
                0.,
                ctx.detail_face,
                window,
            )
            .width
    };
    let pct_gap = if pct_width > 0. { ctx.metrics.gap } else { 0. };
    (detail_right - pct_width - pct_gap - label_left).max(0.)
}

/// Active usage only when the rail has room for a visible bar, preventing empty row growth on narrow rails.
pub(super) fn active_for_width(
    ctx: &FitContext<'_>,
    row: &DrawnRow,
    window: &Window,
    cache: &mut text::Cache,
) -> Option<DriveUsage> {
    let usage = active(ctx.model, row)?;
    if bar_room(ctx, row, window, cache) < bar_height(ctx.base) {
        return None;
    }
    Some(usage)
}

pub(super) fn row_extra(
    ctx: &FitContext<'_>,
    row: &DrawnRow,
    window: &Window,
    cache: &mut text::Cache,
) -> f32 {
    if active_for_width(ctx, row, window, cache).is_none() {
        return 0.;
    }
    let scale = ctx.base / BODY;
    if ctx.model.drive_size_shown && !row.size.is_empty() {
        (10. * scale).round().max(10.)
    } else {
        (6. * scale).round().max(6.)
    }
}

pub(super) struct BarInput<'a> {
    pub usage: DriveUsage,
    pub usage_label: &'a str,
    pub base: f32,
    pub top: f32,
    pub row_height: f32,
    pub nominal_row: f32,
    pub label_left: f32,
    pub label_width: f32,
    pub label_height: f32,
    pub detail_right: f32,
    pub detail_height: f32,
    pub label_slot: UsageLabelSlot,
    pub gap: f32,
    pub rail_width: f32,
    pub detail_face: &'a Typeface,
}

pub(super) fn layout_bar(
    input: &BarInput<'_>,
    window: &Window,
    cache: &mut text::Cache,
) -> (f32, f32, LaidUsage) {
    let scale = input.base / BODY;
    let bar_h = bar_height(input.base);
    let top_pad = ((input.nominal_row - input.label_height) / 2. - 1.).max(2.);
    let label_y = input.top + (top_pad - (1. * scale).round()).max(2.);
    let detail_y = label_y + (input.label_height - input.detail_height) / 2.;
    let pct_text = input.usage_label.to_owned();

    let (bar_y, bar_w, label_rect) = match input.label_slot {
        UsageLabelSlot::BelowSize => {
            let pct_run = cache.get(
                &pct_text,
                input.detail_face.caption,
                input.rail_width,
                0.,
                input.detail_face,
                window,
            );
            let pct_x = (input.detail_right - pct_run.width).max(input.label_left);
            let pct_y = (detail_y + input.detail_height + (1. * scale).round()).round();
            let bar_y = (pct_y + (pct_run.height - bar_h) / 2.)
                .round()
                .max(label_y + input.label_height + 1.);
            let pct_gap = if pct_run.width > 0. { input.gap } else { 0. };
            // The bar shares the second line only with the percentage, not the drive size above.
            let bar_w = (pct_x - pct_gap - input.label_left).max(0.);
            (
                bar_y,
                bar_w,
                Some(Rect::new(pct_x, pct_y, pct_run.width, pct_run.height)),
            )
        }
        UsageLabelSlot::Inline => {
            let gap = (3. * scale).round().max(2.);
            let bottom_pad = (6. * scale).round().max(5.);
            let bar_y = (label_y + input.label_height + gap)
                .min(input.top + input.row_height - bottom_pad - bar_h)
                .max(label_y + input.label_height + 1.)
                .round();
            (bar_y, input.label_width, None)
        }
    };

    let frac = input.usage.fraction().clamp(0., 1.);
    let fill_width = if bar_w <= 0. || frac <= 0. {
        0.
    } else {
        (bar_w * frac).max(bar_h).min(bar_w)
    };
    let tone = if input.usage.is_warning() {
        UsageTone::Warning
    } else {
        UsageTone::Accent
    };
    (
        label_y,
        detail_y,
        LaidUsage {
            bar_rect: Rect::new(input.label_left, bar_y, bar_w, bar_h),
            fill_width,
            percent: input.usage.percent(),
            tone,
            label: pct_text,
            label_rect,
        },
    )
}

pub(super) fn fill_color(tone: UsageTone, palette: &Palette) -> gpui::Hsla {
    match tone {
        UsageTone::Accent => palette.accent,
        UsageTone::Warning => palette.error_on_surface,
    }
}

pub(super) fn paint_usage(
    usage: &LaidUsage,
    prepared: Option<&text::Prepared>,
    palette: &Palette,
    detail_ink: gpui::Hsla,
    window: &mut Window,
) {
    if usage.bar_rect.width > 0. && usage.bar_rect.height > 0. {
        let radius = px(usage.bar_rect.height / 2.);
        window.paint_quad(
            fill(
                box_of(usage.bar_rect),
                palette.foreground.opacity(TRACK_ALPHA),
            )
            .corner_radii(radius),
        );
        if usage.fill_width > 0. {
            let filled = Rect::new(
                usage.bar_rect.x,
                usage.bar_rect.y,
                usage.fill_width,
                usage.bar_rect.height,
            );
            window.paint_quad(
                fill(box_of(filled), fill_color(usage.tone, palette)).corner_radii(radius),
            );
        }
    }
    if let (Some(rect), Some(text)) = (usage.label_rect, prepared) {
        text.paint(rect.x, rect.y, rect.height, detail_ink, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive_row(label: &str, size: &str, mounted: bool, pct: Option<u8>) -> DrawnRow {
        DrawnRow {
            label: label.into(),
            glyph: "drive",
            owned: None,
            mark: RowMark::None,
            group: Group::Device,
            kind: Kind::Disk,
            mounted: Some(mounted),
            releasable: false,
            error: None,
            size: size.into(),
            usage: pct.map(DriveUsage::from_percent),
            usage_label: pct.map_or_else(String::new, |p| format!("{p}%")).into(),
        }
    }

    #[gpui::test]
    fn narrow_rail_never_grows_row_for_zero_width_bar(cx: &mut gpui::TestAppContext) {
        let (_view, mut cx) = cx.add_window_view(|_, _| gpui::Empty);
        let sections = vec![DrawnSection {
            heading: "DEVICES".into(),
            caseless: false,
            has_add: false,
            rows: vec![drive_row("minipc", "512.1 GB", true, Some(64))],
        }];
        let model = RowsModel {
            drive_size_shown: true,
            drive_usage: DriveUsageMode::Shown,
            ..RowsModel::default()
        };
        let mut cache = text::Cache::default();
        cx.update(|window, _| {
            let face20 = Typeface::omarchy_default().at_base(20);
            let metrics20 = RailMetrics::for_typeface(&face20);
            let wide = super::super::layout::layout(
                &sections,
                (160., 400.),
                &face20,
                &face20,
                &model,
                window,
                &mut cache,
            );
            let row20 = &wide.rows[0];
            if let Some(bar) = &row20.usage {
                assert!(bar.bar_rect.width >= bar.bar_rect.height && bar.bar_rect.width > 0.);
            } else {
                assert_eq!(row20.rect.height, metrics20.row);
            }
            // Ultra-narrow width leaves no positive bar room at size 20: row stays compact.
            let tight = super::super::layout::layout(
                &sections,
                (110., 400.),
                &face20,
                &face20,
                &model,
                window,
                &mut cache,
            );
            assert!(tight.rows[0].usage.is_none());
            assert_eq!(tight.rows[0].rect.height, metrics20.row);
        });
    }

    #[gpui::test]
    fn usage_row_aligns_mark_with_label_while_compact_row_stays_centered(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_view, mut cx) = cx.add_window_view(|_, _| gpui::Empty);
        let sections = vec![DrawnSection {
            heading: "DEVICES".into(),
            caseless: false,
            has_add: false,
            rows: vec![
                drive_row("minipc", "", true, Some(91)),
                drive_row("Backup", "", false, None),
            ],
        }];
        let model = RowsModel {
            drive_usage: DriveUsageMode::Shown,
            ..RowsModel::default()
        };
        let mut cache = text::Cache::default();
        cx.update(|window, _| {
            let face = Typeface::omarchy_default();
            let metrics = RailMetrics::for_typeface(&face);
            let laid = super::super::layout::layout(
                &sections,
                (192., 400.),
                &face,
                &face,
                &model,
                window,
                &mut cache,
            );
            let (mounted, unmounted) = (&laid.rows[0], &laid.rows[1]);
            let mounted_slot = super::super::paint::mark_slot(mounted, &metrics);
            let unmounted_slot = super::super::paint::mark_slot(unmounted, &metrics);
            let mounted_mid = mounted.rect.y + (mounted.rect.height - metrics.icon) / 2.;
            assert!(f32::from(mounted_slot.origin.y) < mounted_mid - 2.);
            assert_eq!(
                f32::from(unmounted_slot.origin.y),
                unmounted.rect.y + (unmounted.rect.height - metrics.icon) / 2.
            );
            assert_eq!(mounted.usage.as_ref().unwrap().bar_rect.height, 3.);
        });
    }
}
