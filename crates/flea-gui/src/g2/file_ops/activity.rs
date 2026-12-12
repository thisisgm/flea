//! The Jobs card, its progress bars and the folded activity strip.
use super::feedback::{label, runs};
use super::geometry::Metrics;
use super::glyph::{self, Glyph, Paint};
use super::model::Operations;
use super::palette::CardPalette;
use super::press::Press;
use super::view::{button, rule, Scene};
use crate::feedback::spinner::{self, Mode};
use flea::i18n::I18n;
use flea::ui_logic_file_ops::{
    card::{self, ButtonState},
    jobs::{self, Block, State},
};
use gpui::{div, prelude::*, px, Div, Hsla, SharedString};

fn bar(palette: &CardPalette, track: f32, share: f64) -> Div {
    div()
        .relative()
        .flex_none()
        .h(px(card::JOBS_BAR))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(palette.muted_frame.opacity(card::JOBS_TRACK_ALPHA)),
        )
        .child(
            div()
                .debug_selector(|| "op1-bar-fill".into())
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(px(card::fill_width(track, share)))
                .bg(palette.accent_frame),
        )
}

pub(super) fn small(text: String, ink: Hsla) -> Div {
    div()
        .text_size(px(card::JOBS_SMALL))
        .line_height(px(card::JOBS_SMALL_LINE))
        .text_color(ink)
        .truncate()
        .child(text)
}

pub fn block(scene: &Scene, track: f32, block: &Block, mode: Mode) -> Div {
    let (palette, id) = (scene.palette, block.id);
    let paint = scene
        .feedback
        .filter(|(observed, _)| *observed == id)
        .map(|(_, paint)| paint);
    let still = (block.state == State::Waiting)
        .then(|| spinner::spiral_seconds(WAITING_PHASE))
        .or(scene.pinned);
    let (head_ink, mark): (Hsla, Glyph) = match block.state {
        // A failed head and its alert take the error role as text on the card's surface.
        State::Failed => (
            palette.error_on_surface,
            Glyph::svg(glyph::ALERT, card::JOBS_MARK, palette.error_on_surface),
        ),
        // TransferCard.qml draws its spiral in the muted frame ink; a waiting job holds it still at 55%.
        _ => {
            let ink = if block.mark_dim {
                palette.muted_frame.opacity(card::JOBS_WAITING_ALPHA)
            } else {
                palette.muted_frame
            };
            (palette.foreground, spiral(still, block.id, mode, ink))
        }
    };
    let head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(card::JOBS_GAP))
        .text_size(px(card::JOBS_HEAD))
        .line_height(px(card::JOBS_HEAD_LINE))
        .child(
            div()
                .flex_none()
                .debug_selector(move || format!("op1-job-{id}-mark"))
                .child(mark),
        )
        .child(
            label(paint)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(head_ink)
                .child(block.head.clone()),
        );
    let mut out = div()
        .debug_selector(move || format!("op1-job-{id}"))
        .flex()
        .flex_col()
        .gap(px(card::JOBS_GAP))
        .child(head);
    let failed = block.state == State::Failed;
    out = out.children(
        super::feedback::file(palette, &block.file, paint, failed)
            .map(|file| file.debug_selector(move || format!("op1-job-{id}-file"))),
    );
    for line in &block.output {
        out = out.child(small(line.clone(), palette.muted));
    }
    if let Some(share) = block.bar {
        out = out
            .child(bar(palette, track, share).debug_selector(move || format!("op1-job-{id}-bar")));
    }
    if !block.line.is_empty() {
        out = out.child(
            runs(palette, &block.line)
                .text_size(px(card::JOBS_SMALL))
                .line_height(px(card::JOBS_SMALL_LINE))
                .observed(paint),
        );
    }
    let buttons = block.buttons.iter().fold(
        div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(card::BUTTON_GAP)),
        |row, action| {
            row.child(button(
                scene,
                Press::Job(block.id, *action),
                scene.catalog.tr(action.label_key()),
                ButtonState::default(),
            ))
        },
    );
    if block.cancelling {
        let m = Metrics::new(scene.typeface);
        out.child(
            div()
                .h(px(m.button))
                .flex()
                .justify_end()
                .items_center()
                .text_size(px(m.body))
                .text_color(palette.muted)
                .debug_selector(move || format!("op1-job-{id}-cancelling"))
                .child(scene.catalog.tr("send.rclone.cancelling")),
        )
    } else {
        out.child(buttons)
    }
}

// The jobs board's still frame: the dash on the inner turns, units 54 to 114 of the spiral.
const WAITING_PHASE: f32 = 27.;

fn spiral(still: Option<f32>, id: u64, mode: Mode, ink: Hsla) -> Glyph {
    Glyph {
        paint: Paint::Spiral { id, mode, still },
        side: card::JOBS_MARK,
        ink,
    }
}

// The Jobs card: every unfinished or failed job as its own block, newest on top, full-width hairlines between.
pub fn jobs_card(model: &Operations, scene: &Scene, window: (f32, f32)) -> Option<Div> {
    jobs_snapshot(&model.jobs, &model.blocks, scene, window)
}

pub(super) fn jobs_snapshot(
    jobs: &flea::ui_logic_file_ops::jobs::Jobs,
    blocks: &[(flea::ui_logic_file_ops::JobRow, Block)],
    scene: &Scene,
    window: (f32, f32),
) -> Option<Div> {
    if jobs.folded || !jobs.visible() {
        return None;
    }
    let palette = scene.palette;
    let track = card::jobs_track(window.0);
    let mut out = div()
        .debug_selector(|| "op1-jobs".into())
        .w(px(
            card::JOBS_WIDTH.min((window.0 - 2. * card::JOBS_RIGHT).max(0.))
        ))
        .p(px(card::JOBS_PADDING))
        .flex()
        .flex_col()
        .gap(px(card::JOBS_GAP))
        .bg(palette.surface)
        .border_1()
        .border_color(palette.muted_frame)
        .rounded(px(palette.radius))
        .text_color(palette.foreground);
    for (at, (row, built)) in blocks.iter().enumerate() {
        if at > 0 {
            out = out.child(
                rule(palette)
                    .mx(px(-card::JOBS_PADDING))
                    .my(px(card::JOBS_RULE_MARGIN))
                    .debug_selector(move || format!("op1-jobs-rule-{at}")),
            );
        }
        out = out.child(block(scene, track, built, Mode::for_job(&row.kind)));
    }
    Some(out)
}

// The strip's two runs, one padding before the disk facts: the oldest unfinished head in the foreground, the count muted.
pub fn strip(model: &Operations, palette: &CardPalette, catalog: &I18n) -> Option<Div> {
    let (head, count) = jobs::strip(catalog, &model.jobs)?;
    let mut out = div()
        .flex()
        .flex_row()
        .whitespace_nowrap()
        .mr(px(card::STRIP_GAP))
        .child(
            div()
                .text_color(palette.foreground)
                .child(SharedString::from(head)),
        );
    if !count.is_empty() {
        out = out.child(div().text_color(palette.muted).child(count));
    }
    Some(out)
}
