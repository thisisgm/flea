use std::{borrow::Cow, sync::OnceLock};

pub const BUNDLED_FAMILY: &str = "JetBrains Mono NL";
pub(crate) const REGULAR: &[u8] = FACES[0];

const FACES: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/JetBrainsMonoNL-Regular.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMonoNL-Medium.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMonoNL-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMonoNL-Bold.ttf"),
];

const STOCK_FAMILIES: [&str; 15] = [
    "DejaVu Sans Mono",
    "Liberation Mono",
    "FreeMono",
    "Nimbus Mono PS",
    "Courier 10 Pitch",
    "Noto Sans Mono",
    "Noto Mono",
    "Droid Sans Mono",
    "Bitstream Vera Sans Mono",
    "Nimbus Mono L",
    "Ubuntu Sans Mono",
    "Ubuntu Mono",
    "Adwaita Mono",
    "Cantarell",
    "monospace",
];

pub(super) fn ensure_installed(cx: &mut gpui::App, family: &str) {
    if family != BUNDLED_FAMILY {
        return;
    }
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| register(cx));
}

fn register(cx: &mut gpui::App) {
    let text = cx.text_system();
    // Installed faces load first and win at their own weights; the bundled ones fill the weights a partial family lacks.
    if text
        .all_font_names()
        .iter()
        .any(|name| name == BUNDLED_FAMILY)
    {
        text.resolve_font(&gpui::font(BUNDLED_FAMILY));
    }
    if let Err(error) = text.add_fonts(FACES.map(Cow::Borrowed).into()) {
        eprintln!("flea-gui: could not register {BUNDLED_FAMILY}: {error}");
    }
}

pub(super) fn select(
    matched: Option<String>,
    omarchy: bool,
    user_fontconfig: bool,
    fallback: &str,
) -> String {
    match matched {
        Some(family)
            if !omarchy
                && !user_fontconfig
                && STOCK_FAMILIES
                    .iter()
                    .any(|stock| stock.eq_ignore_ascii_case(&family)) =>
        {
            BUNDLED_FAMILY.to_owned()
        }
        Some(family) => family,
        None => fallback.to_owned(),
    }
}

#[cfg(test)]
#[path = "bundled_font_tests.rs"]
mod tests;
