//! Storage usage calculation for mounted drive rows; no I/O here.
use crate::i18n::I18n;

/// Used share on a mounted drive, stored in permille (0..=1000) for exact equality and smooth bar fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriveUsage {
    permille: u16,
}

impl DriveUsage {
    /// Drives shown as 90% or above tint their usage bar with the theme warning/danger role.
    pub const WARN_PERCENT: u8 = 90;

    /// Compute used share from statfs `f_bavail` and `f_blocks`; zero total blocks is unknown.
    pub fn from_blocks(bavail: u64, blocks: u64) -> Option<Self> {
        if blocks == 0 {
            return None;
        }
        let used = u128::from(blocks.saturating_sub(bavail));
        let total = u128::from(blocks);
        let permille = ((used * 1000 + total / 2) / total).min(1000) as u16;
        Some(Self { permille })
    }

    /// Construct from a whole percentage (0..=100), clamped at 100.
    pub const fn from_percent(percent: u8) -> Self {
        let clamped = if percent > 100 { 100 } else { percent };
        Self {
            permille: (clamped as u16) * 10,
        }
    }

    /// Rounded whole percentage (0..=100) for the muted right-aligned caption.
    pub const fn percent(self) -> u8 {
        let rounded = (self.permille + 5) / 10;
        if rounded > 100 {
            100
        } else {
            rounded as u8
        }
    }

    /// Fractional fill width in 0.0..=1.0 for the horizontal usage bar.
    pub fn fraction(self) -> f32 {
        f32::from(self.permille) / 1000.0
    }

    /// Whether the displayed usage reached the warning/danger threshold.
    pub const fn is_warning(self) -> bool {
        self.percent() >= Self::WARN_PERCENT
    }

    /// Localized percentage caption using the catalog `progress.percent` pattern.
    pub fn format_percent(self, i18n: &I18n) -> String {
        i18n.tr_args(
            "progress.percent",
            &[&i18n.locale().format_count(i64::from(self.percent()))],
        )
    }
}
