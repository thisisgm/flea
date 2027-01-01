use gpui::Hsla;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Colors {
    pub fg: Hsla,
    pub bright: Hsla,
    pub accent: Hsla,
    pub focus: Hsla,
    pub on_accent: Hsla,
    pub quiet: Hsla,
    pub quiet_row: Hsla,
    pub quiet_cursor: Hsla,
    pub rail_wash: Hsla,
    pub rail_quiet: Hsla,
    pub off: Hsla,
    pub disabled_ink: Hsla,
    pub muted: Hsla,
    pub control_ink: Hsla,
    pub secondary_focus: [Hsla; 3],
    pub secondary_washed: [Hsla; 3],
    pub secondary: [Hsla; 4],
    pub primary: [Hsla; 3],
    pub primary_tint: [Hsla; 3],
    pub primary_label: Hsla,
    pub off_thumb: Hsla,
    pub urgent: Hsla,
    pub urgent_solid: [Hsla; 3],
    pub urgent_tint: [Hsla; 3],
    pub bezel: Hsla,
    pub urgent_label: Hsla,
    pub field: Hsla,
    pub field_focus: Hsla,
    pub field_error: Hsla,
    pub field_error_focus: Hsla,
    pub well: Hsla,
    pub pill: Hsla,
    pub pill_ink: Hsla,
    pub idle: Hsla,
    pub hover_fill: Hsla,
    pub hover_ink: Hsla,
    pub segments: Segments,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Segments {
    pub well: Hsla,
    pub thumb: Hsla,
    pub thumb_ink: Hsla,
    pub idle: Hsla,
    pub hover: Hsla,
    pub hover_ink: Hsla,
    pub press: Hsla,
    pub thumb_press: Hsla,
    pub ghost: Hsla,
    pub ghost_ink: Hsla,
    pub off_ink: Hsla,
}

pub(crate) const ROW_FOCUS: f32 = 0.08;
pub(crate) const ROW_HOVER: f32 = 0.04;
pub(crate) const CURSOR: f32 = 0.18;
pub(crate) const MARK: f32 = 0.16;
