//! One-shot rasterizer for the font specimen jail.
use super::{FONT_LIMIT, MAX_PX, MIN_PX, TEXT_LIMIT};
use flea::ui_logic_doc_preview::font::{
    INKED_SHEET_FILES, MAX_BATCH_PIXELS, SPECIMEN_LINES as ROWS,
};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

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
    scale: f32,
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
            _ => return None,
        };
        let slot = match slot.as_str() {
            "look" => Slot::Look,
            "column" => Slot::Column,
            _ => return None,
        };
        let (rest, scale) = match rest.split_last() {
            Some((last, rest)) if last.starts_with("scale=") && matches!(kind, Kind::Sheet(_)) => (
                rest,
                flea::ui_logic_doc_preview::font::raster_scale(&last[6..])?,
            ),
            _ => (rest, 1.),
        };
        let logical = |value: &str| {
            let physical = f32::from(physical_size(value)?);
            Some((physical / scale).round() as u16)
        };
        let sizes = csv(sizes, logical)?;
        let code_size = match rest {
            [] => None,
            [px] if matches!(kind, Kind::Sheet(Some(_))) => Some(logical(px)?),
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
            scale,
            text,
        })
    }

    fn count(&self) -> usize {
        match self.kind {
            Kind::Sheet(Some(_)) => INKED_SHEET_FILES,
            Kind::Sheet(None) => ROWS,
            Kind::Sample => self.sizes.len(),
        }
    }

    fn draw(&self, outputs: Vec<File>, confine: bool) -> Option<()> {
        let (file, metadata) =
            crate::backend::regfile::open_if_regular_with_meta(&self.input, 0).ok()?;
        if confine {
            flea::forkjail::confine_preopened()?;
        }
        let bytes = read_font(file, metadata.len())?;
        let mut painter = raster::Painter::new(&bytes)?;
        let mut files = outputs.into_iter();
        painter.density = self.scale;
        match self.kind {
            Kind::Sheet(inks) => self.draw_sheet(&mut painter, &mut files, inks),
            Kind::Sample => {
                for px in self.sizes {
                    let line = lines::Line::plain(self.text, px, self.foreground);
                    painter.draw_sample(&line)?.write(files.next()?).ok()?;
                }
                Some(())
            }
        }
    }

    fn draw_sheet(
        &self,
        painter: &mut raster::Painter<'_>,
        files: &mut impl Iterator<Item = File>,
        inks: Option<[Colour; INKS]>,
    ) -> Option<()> {
        let count = self.count();
        let share = MAX_BATCH_PIXELS / count;
        let mut remaining = MAX_BATCH_PIXELS;
        let mut has_ink = false;
        for (index, line) in lines::specimens(self).iter().enumerate() {
            // Unused pixels from earlier rows can keep a later row at full size.
            let limit = remaining - (count - index - 1) * share;
            let image = if index == 0 {
                painter.draw_display(line, limit)
            } else {
                painter.draw(line, limit)
            };
            has_ink |= image.is_some();
            let image = image.unwrap_or_else(raster::Image::transparent);
            remaining -= image.area();
            image.write(files.next()?).ok()?;
        }
        if let Some(inks) = inks {
            let lines = lines::example(self, inks);
            painter
                .draw_code(&lines, self.code_size)
                .unwrap_or_else(raster::Image::transparent)
                .write(files.next()?)
                .ok()?;
        }
        has_ink.then_some(())
    }

    fn output_files(&self) -> Option<Vec<File>> {
        (0..self.count())
            .map(|index| {
                let path = self.output.join(format!("{index}.png"));
                let file = File::options()
                    .write(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(path)
                    .ok()?;
                let meta = file.metadata().ok()?;
                (meta.is_file() && meta.len() == 0).then_some(file)
            })
            .collect()
    }
}

fn read_font(file: impl Read, len: u64) -> Option<Vec<u8>> {
    if len > FONT_LIMIT {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    // Read only the statted extent; growth or truncation during this read invalidates the job.
    let mut file = file.take(len + 1);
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
        .and_then(|request| request.draw(request.output_files()?, true))
        .is_some()
    {
        0
    } else {
        1
    }
}
