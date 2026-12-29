// Resolve the selected font, keep remote reads bounded, and return one cached sample set.
use crate::backend::aliases::Aliases;
use crate::backend::archivework::Work;
use crate::backend::fontinfo::cache::{
    is_png, key, lookup, publish_legacy, publish_specimen, require_legacy, revision, WORK_TAG,
};
use crate::backend::fontinfo::{self, Facts};
use crate::backend::iomount;
use crate::backend::mime::Db;
use crate::backend::mountinfo::MountTable;
use crate::backend::regfile::RegularFile;
use crate::error::{io_message, FleaError};
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::fs::{self, File, Metadata};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

#[path = "stage.rs"]
mod stage;
use stage::{Turn, COPY_LIMIT};
mod jobs;
mod request;
mod worker;
pub use jobs::spawn;
use request::{label_text, Options, Slot};
pub use request::{Ask, SAMPLES};
pub(super) use request::{Batch, Specimen};

const MAGICK: &str = "magick";
const CHANGED_FONT: &str = "that font changed while it was being previewed";
// TrueType and OpenType (font/ttf, font/otf) and the collection type, by canonical name after aliases.
const FONT_TYPES: [&str; 3] = ["font/ttf", "font/otf", "font/collection"];

// Sample output: {"t":"fontlooked","id":4,"family":"Inter","style":"Bold","glyphs":2548,"files":["/c/a-0.png","/c/a-1.png","/c/a-2.png"]}
fn looked_line(id: usize, facts: &Facts, files: &[PathBuf], revision: Option<&str>) -> String {
    let mut line = format!(r#"{{"t":"fontlooked","id":{}"#, id);
    if let Some(revision) = revision {
        line.push_str(&format!(r#","revision":"{}""#, escape(revision)));
    }
    for (key, value) in [("family", &facts.family), ("style", &facts.style)] {
        if let Some(text) = value {
            line.push_str(&format!(r#","{}":"{}""#, key, escape(text)));
        }
    }
    if let Some(n) = facts.glyphs {
        line.push_str(&format!(r#","glyphs":{}"#, n));
    }
    let files: Vec<String> = files
        .iter()
        .map(|f| format!(r#""{}""#, escape(&f.exact_text())))
        .collect();
    line.push_str(&format!(r#","files":[{}]}}"#, files.join(",")));
    line
}

// Sample output: {"t":"fontlooked","id":4,"err":"ImageMagick is not installed"}
pub fn failed_line(id: usize, err: &str) -> String {
    format!(
        r#"{{"t":"fontlooked","id":{},"err":"{}"}}"#,
        id,
        escape(err)
    )
}

// One process, three images: -write then +delete is how magick makes several files from one run.
pub fn argv(program: &str, font: &Path, ask: &Ask, label: &str, out: &[PathBuf]) -> Vec<String> {
    let [define, literal] = flea::ui_logic_print_convert::output::MAGICK_LITERAL;
    let mut a: Vec<String> = [
        program,
        define,
        literal,
        "-background",
        &ask.bg,
        "-fill",
        &ask.fg,
        "-font",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(flea::ui_logic_print_convert::output::magick_font(font));
    for (i, px) in ask.sizes.iter().enumerate() {
        a.push("-pointsize".to_string());
        a.push(px.to_string());
        a.push(format!("label:{}", label));
        if i + 1 < ask.sizes.len() {
            a.push("-write".to_string());
            a.push(flea::ui_logic_print_convert::output::magick_output(&out[i]));
            a.push("+delete".to_string());
        } else {
            a.push(flea::ui_logic_print_convert::output::magick_output(&out[i]));
        }
    }
    a
}

type Runner<'a> =
    dyn FnMut(&[String], &Path, &mut Work, Option<&File>) -> Result<(), FleaError> + 'a;

// A cache miss draws one batch in a private work directory. A hit never starts a renderer.
pub fn answer(
    ask: &Ask,
    mime: &Db,
    aliases: &Aliases,
    root: &Path,
    program: &str,
    turn: Turn,
    run: &mut Runner,
) -> String {
    look(ask, mime, aliases, root, program, turn, run)
        .unwrap_or_else(|err| failed_line(ask.id, &err))
}

fn look(
    ask: &Ask,
    mime: &Db,
    aliases: &Aliases,
    root: &Path,
    program: &str,
    turn: Turn,
    run: &mut Runner,
) -> Result<String, String> {
    let options = ask.check()?;
    turn.check()?;
    let name = ask
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let kind = mime.lookup(&name).map(|m| aliases.canonical(m));
    // Equal-weight *.otf rules can resolve to an OpenDocument formula template; only readable font tables admit that case.
    let ambiguous_otf = name.to_ascii_lowercase().ends_with(".otf")
        && kind == Some("application/vnd.oasis.opendocument.formula-template");
    if !ambiguous_otf && !kind.is_some_and(|m| FONT_TYPES.contains(&m)) {
        return Err("only TrueType and OpenType fonts are drawn".to_string());
    }
    // Absolute and canonical, so magick can never read the font as an option.
    let table = iomount::mount_table().unwrap_or_else(|_| MountTable::empty());
    let (font, meta) = resolve(&ask.path, &table, turn)?;
    turn.check()?;
    let key = key(&font, &meta, ask);
    let revision = (!matches!(options.specimen, Specimen::Legacy)).then(|| revision(&meta));
    // The worker loads its face into memory. Keep oversized files on the original
    // three-label path, which lets ImageMagick seek directly in the source.
    let legacy = matches!(options.specimen, Specimen::Legacy) || meta.len() > COPY_LIMIT;
    if legacy && matches!(options.specimen, Specimen::Code(_)) {
        return Err("that font is too large for a code specimen".to_owned());
    }
    let stop = || turn.superseded();
    let kind = if legacy {
        &Specimen::Legacy
    } else {
        &options.specimen
    };
    let hit = lookup(root, &key, kind, &stop, || {
        let path = font.clone();
        let expected = meta.clone();
        let facts = read_on_mount(&font, &table, turn, move || {
            read_cached_facts(&path, &expected)
        })?;
        verify_selection(&ask.path, &table, turn, &font, &meta)?;
        Ok(facts)
    })?;
    turn.check()?;
    if let Some((facts, files)) = hit {
        return Ok(looked_line(ask.id, &facts, &files, revision.as_deref()));
    }
    if legacy {
        require_legacy(root, &key).map_err(|e| e.to_string())?;
    }
    let (staged, source, (facts, drawing)) = if table.is_remote(&font) && meta.len() <= COPY_LIMIT {
        let work = open_work(root)?;
        let source = stage::copy(&font, &meta, &table, &work.dir, turn)?;
        let tables = read_tables(&source, ask, ambiguous_otf, None)?;
        (Some(work), source, tables)
    } else {
        let (path, ask) = (font.clone(), ask.clone());
        let expected = meta.clone();
        let tables = read_on_mount(&font, &table, turn, move || {
            read_tables(&path, &ask, ambiguous_otf, Some(&expected))
        })?;
        (None, font.clone(), tables)
    };
    turn.check()?;
    let mut work = match staged {
        Some(work) => work,
        None => open_work(root)?,
    };
    // A refusal names the font the user picked, never its private copy.
    let error = |e: FleaError| e.msg.replace(&*source.exact_text(), &font.exact_text());
    let verify = || {
        turn.check()?;
        verify_selection(&ask.path, &table, turn, &font, &meta)
    };
    let files = match drawing {
        Drawing::Native { input, text, batch } => {
            let dir = work.dir.join(worker::OUTPUT_LEAF);
            fs::create_dir(&dir).map_err(|e| io_message(&e))?;
            let inner = worker::argv(ask, options, &text, batch);
            run(&inner, &source, &mut work, Some(&input)).map_err(error)?;
            verify()?;
            publish_specimen(root, &key, &dir, batch, &stop)
        }
        Drawing::Label(label) => {
            let drawn: Vec<_> = (0..SAMPLES)
                .map(|i| work.dir.join(format!("{i}.png")))
                .collect();
            let inner = argv(program, &source, ask, &label, &drawn);
            run(&inner, &source, &mut work, None).map_err(error)?;
            verify()?;
            if !drawn.iter().all(|f| is_png(f)) {
                return Err("ImageMagick did not draw the sample".to_string());
            }
            publish_legacy(root, &key, &drawn, &stop)
        }
    }
    .map_err(|e| e.to_string())?;
    turn.check()?;
    Ok(looked_line(ask.id, &facts, &files, revision.as_deref()))
}

fn read_on_mount<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    turn: Turn,
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    stage::read_paced(
        path,
        table,
        iomount::CALL_DEADLINE,
        move || turn.superseded(),
        move |_| read(),
    )
}

fn resolve(path: &Path, table: &MountTable, turn: Turn) -> Result<(PathBuf, Metadata), String> {
    let selected = path.to_owned();
    read_on_mount(path, table, turn, move || {
        let font = fs::canonicalize(selected).map_err(|e| io_message(&e))?;
        let meta = fs::symlink_metadata(&font).map_err(|e| io_message(&e))?;
        if !meta.is_file() {
            return Err("that is not a regular file".to_string());
        }
        Ok((font, meta))
    })
}

fn verify_selection(
    selected: &Path,
    table: &MountTable,
    turn: Turn,
    font: &Path,
    expected: &Metadata,
) -> Result<(), String> {
    // Re-resolve the selected path so that a retargeted alias cannot return the old face.
    let (current, meta) = resolve(selected, table, turn)?;
    if current != font {
        return Err(CHANGED_FONT.to_owned());
    }
    verify_identity(expected, &meta)?;
    turn.check()
}

fn open_font(path: &Path) -> Result<(RegularFile, Metadata), String> {
    crate::backend::regfile::open_if_regular_with_meta(path, libc::O_NOFOLLOW)
        .map_err(|e| io_message(&e))
}

fn file_metadata(file: &RegularFile) -> Result<Metadata, String> {
    file.metadata().map_err(|e| io_message(&e))
}

fn read_cached_facts(path: &Path, expected: &Metadata) -> Result<Facts, String> {
    let (mut input, current) = open_font(path)?;
    verify_identity(expected, &current)?;
    let facts = fontinfo::parse(&mut input, current.len());
    verify_identity(expected, &file_metadata(&input)?)?;
    Ok(facts)
}

fn verify_identity(expected: &Metadata, current: &Metadata) -> Result<(), String> {
    // The same identity fields that cache::stamp records for the input.
    if expected.dev() == current.dev()
        && expected.ino() == current.ino()
        && expected.len() == current.len()
        && expected.mtime() == current.mtime()
        && expected.mtime_nsec() == current.mtime_nsec()
        && expected.ctime() == current.ctime()
        && expected.ctime_nsec() == current.ctime_nsec()
    {
        Ok(())
    } else {
        Err(CHANGED_FONT.to_owned())
    }
}

enum Drawing {
    Label(String),
    Native {
        input: File,
        text: String,
        batch: Batch,
    },
}

fn read_tables(
    font: &Path,
    ask: &Ask,
    ambiguous_otf: bool,
    resolved: Option<&Metadata>,
) -> Result<(Facts, Drawing), String> {
    let options = ask.options.as_ref().map_err(|err| *err)?;
    let (mut input, current) = open_font(font)?;
    if let Some(expected) = resolved {
        verify_identity(expected, &current)?;
    }
    let dir = fontinfo::directory(&mut input, current.len()).unwrap_or_default();
    let facts = fontinfo::facts_in(&mut input, current.len(), &dir);
    if ambiguous_otf && facts == Facts::default() {
        return Err("that file has no readable font tables".to_string());
    }
    let ranges = fontinfo::sample::ranges_in(&mut input, current.len(), &dir);
    verify_identity(&current, &file_metadata(&input)?)?;
    let Some(batch) = options.specimen.native_batch() else {
        let text = fontinfo::sample::choose(&ask.text, &ranges);
        return Ok((facts, Drawing::Label(label_text(&text)?)));
    };
    let fallback = || {
        fontinfo::sample::fallback_text(&ask.text, &ranges, matches!(options.slot, Slot::Column))
    };
    if current.len() > COPY_LIMIT {
        return Ok((facts, Drawing::Label(label_text(&fallback())?)));
    }
    let rich =
        fontinfo::sample::native_text(&ask.text, &ranges).filter(|_| !fontinfo::bitmap_only(&dir));
    let (text, batch) = match rich {
        Some(text) => (text.to_owned(), batch),
        None if matches!(options.specimen, Specimen::Code(_)) => {
            return Err("that font does not cover the code specimen".to_owned());
        }
        None => (fallback(), Batch::Sample),
    };
    Ok((
        facts,
        Drawing::Native {
            input: input.into_inner(),
            text,
            batch,
        },
    ))
}

fn open_work(root: &Path) -> Result<Work, String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)
        .map_err(|e| crate::error::io_message(&e))?;
    Work::new(root, WORK_TAG).map_err(|e| e.msg)
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

#[cfg(test)]
mod specimen_tests;
