use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    Mono,
    Sixteen,
    Indexed,
    #[default]
    Truecolor,
}
impl Depth {
    // NO_COLOR, set and not empty, asks for no colour at all, so it is read before any probe and before the first frame.
    pub fn initial() -> Self {
        if no_color(std::env::var_os("NO_COLOR")) {
            Self::Mono
        } else {
            Self::Sixteen
        }
    }
    // Without a fill to tell it apart, the cursor row reads as reverse video.
    pub fn reverses(self) -> bool {
        matches!(self, Self::Mono | Self::Sixteen)
    }
    // The row attribute that stands in for a missing fill: reverse video on the cursor, underline on a NO_COLOR mark.
    pub fn row_attribute(self, cursor: bool, marked: bool) -> &'static str {
        if cursor && self.reverses() {
            "\x1b[7m"
        } else if marked && self == Self::Mono {
            "\x1b[4m"
        } else {
            ""
        }
    }
    // Without colour a disabled control dims and drops its selection mark, but keeps its focus cue.
    pub fn control_attribute(self, enabled: bool, cursor: bool, marked: bool) -> &'static str {
        match (self, enabled, cursor) {
            (Self::Mono, false, true) => "\x1b[2;7m",
            (Self::Mono, false, false) => "\x1b[2m",
            _ => self.row_attribute(cursor, marked),
        }
    }
    pub fn detect(cancel: &AtomicBool) -> Self {
        if Self::initial() == Self::Mono {
            return Self::Mono;
        }
        let output = |name: &str, arguments: &[&str]| {
            let mut command = std::process::Command::new(name);
            command.args(arguments);
            crate::tui::icons::output(&mut command, cancel).unwrap_or_default()
        };
        let tmux = std::env::var_os("TMUX").is_some_and(|value| !value.is_empty());
        let rgb = if tmux {
            output("tmux", &["display-message", "-p", "#{client_termfeatures}"])
                .split(',')
                .any(|s| s.trim() == "RGB")
        } else {
            matches!(
                std::env::var("COLORTERM").unwrap_or_default().as_str(),
                "truecolor" | "24bit"
            )
        };
        if rgb {
            Self::Truecolor
        } else if output("tput", &["colors"])
            .trim()
            .parse::<usize>()
            .unwrap_or(0)
            >= 256
        {
            Self::Indexed
        } else {
            Self::Sixteen
        }
    }
}
pub(crate) fn no_color(value: Option<std::ffi::OsString>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}
pub(super) fn color(hex: &str, background: bool, depth: Depth) -> String {
    if depth == Depth::Mono {
        return String::new();
    }
    if depth == Depth::Truecolor {
        return super::ansi(hex, background);
    }
    let target = super::rgb(hex).map(|v| (v * 255.0).round() as i32);
    let range = if depth == Depth::Indexed {
        16..256
    } else {
        0..16
    };
    let index = range
        .min_by_key(|&index| {
            let candidate = indexed(index);
            target
                .into_iter()
                .zip(candidate)
                .map(|(a, b)| (a - b).pow(2))
                .sum::<i32>()
        })
        .unwrap_or(7);
    if depth == Depth::Indexed {
        format!("\x1b[{};5;{index}m", if background { 48 } else { 38 })
    } else {
        format!(
            "\x1b[{}m",
            if background { 40 } else { 30 } + index % 8 + if index >= 8 { 60 } else { 0 }
        )
    }
}
// A blended ink can quantise to the ground's own colour at 16 colours, so it takes bright black there, or white on a grey ground.
// Sample input: border "#2a2f33" on ground "#101315" answers "\x1b[90m", never the ground's own "\x1b[30m".
pub(super) fn ink(hex: &str, ground: &str, depth: Depth) -> String {
    let ink = color(hex, false, depth);
    if depth != Depth::Sixteen || ink != color(ground, false, depth) {
        return ink;
    }
    const BRIGHT_BLACK: &str = "\x1b[90m";
    if ink == BRIGHT_BLACK { "\x1b[97m" } else { BRIGHT_BLACK }.into()
}
pub(super) fn indexed(index: usize) -> [i32; 3] {
    const BASIC: [[i32; 3]; 16] = [
        [0, 0, 0],
        [128, 0, 0],
        [0, 128, 0],
        [128, 128, 0],
        [0, 0, 128],
        [128, 0, 128],
        [0, 128, 128],
        [192, 192, 192],
        [128, 128, 128],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [0, 0, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    if index < 16 {
        BASIC[index]
    } else if index < 232 {
        let n = index - 16;
        [n / 36, n / 6 % 6, n % 6].map(|c| if c == 0 { 0 } else { 55 + c as i32 * 40 })
    } else {
        [8 + (index as i32 - 232) * 10; 3]
    }
}
