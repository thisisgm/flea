#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb([u8; 3]),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sgr {
    foreground: Color,
    background: Color,
    flags: u16,
}

impl Sgr {
    // Sample input: "1;38;2;12;34;56" sets bold and an RGB foreground.
    fn apply(&mut self, args: &str) {
        let mut parts = args.split(';').map(|part| {
            if part.is_empty() {
                0
            } else {
                part.parse::<u8>().expect("numeric SGR parameter")
            }
        });
        while let Some(code) = parts.next() {
            match code {
                0 => *self = Self::default(),
                1..=9 => self.flags |= 1 << code,
                22 => self.flags &= !((1 << 1) | (1 << 2)),
                25 => self.flags &= !((1 << 5) | (1 << 6)),
                23 | 24 | 27..=29 => self.flags &= !(1 << (code - 20)),
                30..=37 => self.foreground = Color::Indexed(code - 30),
                40..=47 => self.background = Color::Indexed(code - 40),
                90..=97 => self.foreground = Color::Indexed(code - 90 + 8),
                100..=107 => self.background = Color::Indexed(code - 100 + 8),
                39 => self.foreground = Color::Default,
                49 => self.background = Color::Default,
                38 | 48 => {
                    let mut next = || parts.next().expect("extended color parameter");
                    let color = match next() {
                        2 => Color::Rgb([next(), next(), next()]),
                        5 => Color::Indexed(next()),
                        mode => panic!("unsupported extended color mode {mode}"),
                    };
                    if code == 38 {
                        self.foreground = color;
                    } else {
                        self.background = color;
                    }
                }
                _ => panic!("unsupported SGR code {code}"),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cell {
    glyph: String,
    style: Sgr,
}

// Stateful terminal cell grid that preserves rendition across incremental writes.
pub(super) struct Terminal {
    pub(super) columns: usize,
    pub(super) lines: usize,
    cells: Vec<Vec<Cell>>,
    style: Sgr,
    x: usize,
    y: usize,
}

impl Terminal {
    pub(super) fn new(columns: usize, lines: usize) -> Self {
        let style = Sgr::default();
        Self {
            columns,
            lines,
            cells: vec![
                vec![
                    Cell {
                        glyph: " ".into(),
                        style
                    };
                    columns
                ];
                lines
            ],
            style,
            x: 0,
            y: 0,
        }
    }

    // Sample input: "\x1b[2;5H\x1b[1;31mA" places a bold red A at row 2, column 5.
    pub(super) fn apply(&mut self, stream: &str) {
        let mut chars = stream.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.next() == Some('[') {
                let mut args = String::new();
                for code in chars.by_ref() {
                    if ('@'..='~').contains(&code) {
                        match code {
                            'H' => {
                                let mut nums = args
                                    .split(';')
                                    .map(|s| s.parse::<usize>().unwrap_or(1).saturating_sub(1));
                                self.y = nums.next().unwrap_or(0);
                                self.x = nums.next().unwrap_or(0);
                            }
                            'J' if args == "2" => {
                                for row in &mut self.cells {
                                    row.fill(Cell {
                                        glyph: " ".into(),
                                        style: self.style,
                                    });
                                }
                            }
                            'm' => self.style.apply(&args),
                            _ => {}
                        }
                        break;
                    }
                    args.push(code);
                }
            } else if self.y < self.lines && self.x < self.columns {
                if matches!(c, '\u{2066}'..='\u{2069}') {
                    continue;
                }
                let width = crate::tui::cells::width(c);
                let row = &mut self.cells[self.y];
                if width == 0 {
                    if self.x > 0 {
                        row[self.x - 1].glyph.push(c);
                    }
                } else {
                    row[self.x] = Cell {
                        glyph: c.to_string(),
                        style: self.style,
                    };
                    for cell in row.iter_mut().skip(self.x + 1).take(width - 1) {
                        *cell = Cell {
                            glyph: String::new(),
                            style: self.style,
                        };
                    }
                    self.x += width;
                }
            }
        }
    }

    pub(super) fn assert_matches(&self, expected: &Self, label: &str) {
        for (y, (actual, expected)) in self.cells.iter().zip(&expected.cells).enumerate() {
            for (x, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                assert_eq!(
                    actual,
                    expected,
                    "{label} at row {}, column {}",
                    y + 1,
                    x + 1
                );
            }
        }
    }

    pub(super) fn assert_ground(&self, row: usize, rgb: [u8; 3]) {
        assert_eq!(self.cells[row][0].style.background, Color::Rgb(rgb));
    }
}
