//! One-shot rasterizer for the font specimen jail.
use super::{FONT_LIMIT, MAX_PX, MIN_PX, TEXT_LIMIT};
use flea::ui_logic_doc_preview::font::{
    CODE_CELLS, FIRST_SHEET_FILES, MAX_BATCH_PIXELS, MORE_EXAMPLES, SPECIMEN_LINES as ROWS,
};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[path = "specimen/lines.rs"]
mod lines;
#[path = "specimen/raster.rs"]
mod raster;
#[cfg(test)]
#[path = "specimen/tests.rs"]
mod tests;

type Colour = [u8; 3];
const INKS: usize = 6;

#[derive(Clone, Copy)]
enum Kind {
    Sheet(Option<[Colour; INKS]>),
    Sample,
    Code([Colour; INKS]),
}

#[derive(Clone, Copy)]
enum Slot {
    Look,
    Column,
}

struct Request<'a> {
    input: PathBuf,
    output: PathBuf,
    kind: Kind,
    slot: Slot,
    foreground: Colour,
    sizes: [u16; 3],
    code_size: Option<u16>,
    text: &'a str,
}

impl<'a> Request<'a> {
    fn parse(args: &'a [String]) -> Option<Self> {
        let [font, output, kind, slot, fg, sizes, inks, text, rest @ ..] = args else {
            return None;
        };
        let input = flea::bytename::exact(font.as_str());
        let output = flea::bytename::exact(output.as_str());
        if !input.is_absolute()
            || !output.is_absolute()
            || text.len() > TEXT_LIMIT
            || text.trim().is_empty()
            || text.chars().any(char::is_control)
        {
            return None;
        }
        let kind = match kind.as_str() {
            "sheet" if inks.is_empty() => Kind::Sheet(None),
            "sheet" => Kind::Sheet(Some(csv(inks, colour)?)),
            "sample" if inks.is_empty() => Kind::Sample,
            "code" => Kind::Code(csv(inks, colour)?),
            _ => return None,
        };
        let slot = match slot.as_str() {
            "look" => Slot::Look,
            "column" => Slot::Column,
            _ => return None,
        };
        let sizes = csv(sizes, physical_size)?;
        let code_size = match rest {
            [] => None,
            [px] if matches!(kind, Kind::Code(_) | Kind::Sheet(Some(_))) => {
                Some(physical_size(px)?)
            }
            _ => return None,
        };
        Some(Self {
            input,
            output,
            kind,
            slot,
            foreground: colour(fg)?,
            sizes,
            code_size,
            text,
        })
    }

    fn draw(&self) -> Option<()> {
        if !self.output.is_dir() {
            return None;
        }
        let bytes = read_font(&self.input)?;
        let mut painter = raster::Painter::new(&bytes)?;
        match self.kind {
            Kind::Sheet(inks) => self.draw_sheet(&mut painter, inks),
            Kind::Sample => {
                for (index, px) in self.sizes.into_iter().enumerate() {
                    let line = lines::Line::plain(self.text, px, self.foreground);
                    self.write_image(index, painter.draw_sample(&line)?)?;
                }
                Some(())
            }
            Kind::Code(inks) => {
                for index in 0..MORE_EXAMPLES {
                    let lines = lines::example(self, index + 1, inks);
                    self.write_image(index, painter.draw_code(&lines, self.code_size)?)?;
                }
                Some(())
            }
        }
    }

    fn draw_sheet(
        &self,
        painter: &mut raster::Painter<'_>,
        inks: Option<[Colour; INKS]>,
    ) -> Option<()> {
        let share = MAX_BATCH_PIXELS / FIRST_SHEET_FILES;
        let mut remaining = MAX_BATCH_PIXELS;
        for (index, line) in lines::specimens(self).iter().enumerate() {
            // Reserve one share for each still-unpainted image, including Markdown.
            // Unused room from earlier rows can keep a later sheet row at full size.
            let limit = if inks.is_some() {
                remaining - (FIRST_SHEET_FILES - index - 1) * share
            } else {
                raster::ROW_PIXELS
            };
            let image = painter.draw(line, limit)?;
            remaining -= image.area();
            self.write_image(index, image)?;
        }
        if let Some(inks) = inks {
            let lines = lines::example(self, 0, inks);
            self.write_image(ROWS, painter.draw_code(&lines, self.code_size)?)?;
        }
        Some(())
    }

    fn write_image(&self, index: usize, image: raster::Image) -> Option<()> {
        let file = File::create_new(self.output.join(format!("{index}.png"))).ok()?;
        image.write(file).ok()
    }
}

fn read_font(path: &Path) -> Option<Vec<u8>> {
    let (file, metadata) = crate::backend::regfile::open_if_regular_with_meta(path, 0).ok()?;
    if metadata.len() > FONT_LIMIT {
        return None;
    }
    let mut bytes = vec![0; metadata.len() as usize];
    // Read only the statted extent; growth or truncation during this read invalidates the job.
    let mut file = file.take(metadata.len() + 1);
    file.read_exact(&mut bytes).ok()?;
    (file.read(&mut [0]).ok()? == 0).then_some(bytes)
}

fn colour(value: &str) -> Option<Colour> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([rgb[1], rgb[2], rgb[3]])
}

fn physical_size(value: &str) -> Option<u16> {
    let px = value.parse().ok()?;
    (MIN_PX..=MAX_PX).contains(&px).then_some(px)
}

fn csv<T: Default + Copy, const N: usize>(
    value: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<[T; N]> {
    let mut fields = value.split(',');
    let mut values = [T::default(); N];
    for value in &mut values {
        *value = parse(fields.next()?)?;
    }
    fields.next().is_none().then_some(values)
}

pub(crate) fn run(args: &[String]) -> i32 {
    if Request::parse(args)
        .and_then(|request| request.draw())
        .is_some()
    {
        0
    } else {
        1
    }
}
