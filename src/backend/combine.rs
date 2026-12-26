// Image layout math and ImageMagick commands are shared by the window and terminal cards.
use super::{archivework::Work, convertbatch, opsreq::OpMsg, printconvert, printtool};
use crate::json::{field_str, field_usize};
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
    Arc,
};

pub use flea::ui_logic_print_convert::composition::*;

#[path = "combine_probe.rs"]
mod probe;
#[cfg(test)]
pub(crate) use probe::identify_argv;

pub struct Ask {
    pub request_id: usize,
    pub menu_id: usize,
    pub paths: Vec<PathBuf>,
    pub format: String,
    pub name: String,
    pub layout: String,
    pub spacing: String,
    pub background: String,
    pub columns: usize,
}

impl Ask {
    pub fn parse(line: &str) -> Self {
        let paths = super::printreq::paths(line);
        let format = field_str(line, "format")
            .unwrap_or_else(|| {
                printconvert::combined_format(paths.first().map_or(Path::new(""), PathBuf::as_path))
                    .into()
            })
            .to_ascii_lowercase();
        Self {
            request_id: field_usize(line, "requestId").unwrap_or(0),
            menu_id: field_usize(line, "menuId").unwrap_or(0),
            paths,
            background: field_str(line, "background").unwrap_or_else(|| {
                if format == "jpg" {
                    "White"
                } else {
                    "Transparent"
                }
                .into()
            }),
            format,
            name: field_str(line, "name").unwrap_or_default(),
            layout: field_str(line, "layout").unwrap_or_else(|| "Row".into()),
            spacing: field_str(line, "spacing").unwrap_or_else(|| "None".into()),
            columns: field_usize(line, "columns").unwrap_or(2),
        }
    }
}

fn make(
    ask: &Ask,
    settings: &Settings,
    work: &mut Work,
    cancel: &AtomicBool,
    id: usize,
    tx: &Sender<OpMsg>,
) -> Result<PathBuf, String> {
    let inputs = convertbatch::staged_inputs(&ask.paths, work, cancel)?;
    let probed = probe::probe_inputs(&inputs, work, cancel)?;
    let sizes: Vec<(u32, u32)> = probed.iter().map(|&(w, h, _)| (w, h)).collect();
    let size = shared_size(settings.layout, &sizes)?;
    let mut scaled = Vec::new();
    for (n, input) in inputs.iter().enumerate() {
        convertbatch::progress(
            tx,
            "combine",
            id,
            ask.request_id,
            n,
            inputs.len() + 1,
            &ask.paths[n],
        );
        let output = work.dir.join(format!("scaled-{n}.miff"));
        printtool::boxed(
            probe::scale_step_argv(input, &output, size, settings, n == 0, probed[n].2),
            work,
            cancel,
        )?;
        scaled.push(output);
    }
    convertbatch::progress(
        tx,
        "combine",
        id,
        ask.request_id,
        inputs.len(),
        inputs.len() + 1,
        &ask.paths[0],
    );
    let output = work.dir.join(format!("output.{}", ask.format));
    for command in join_commands(&scaled, &output, size, settings) {
        printtool::boxed(command, work, cancel)?;
    }
    Ok(output)
}

pub fn run(
    ask: Ask,
    sources: printtool::Sources<'_>,
    id: usize,
    cancel: Arc<AtomicBool>,
    tx: &Sender<OpMsg>,
) -> String {
    let mut published = Vec::new();
    let outcome = (|| {
        let kinds = sources.kinds(&ask.paths, &cancel)?;
        if !printconvert::can_combine(&kinds) {
            return Err("Select at least two images to combine.".into());
        }
        let settings = Settings::parse(
            &ask.layout,
            &ask.spacing,
            &ask.background,
            &ask.format,
            ask.columns,
        )?;
        let parent = ask.paths[0]
            .parent()
            .ok_or("the source has no parent folder")?;
        if ask.paths.iter().any(|p| p.parent() != Some(parent)) {
            return Err("The selected images must be in one folder.".into());
        }
        let name = if ask.name.is_empty() {
            printconvert::combined_name(&ask.paths[0], &ask.format)
        } else {
            ask.name.clone()
        };
        if !printconvert::bare_name(&name)
            || printconvert::extension(Path::new(&name)) != ask.format
        {
            return Err("Enter a file name with the chosen format's extension.".into());
        }
        let dest = parent.join(name);
        convertbatch::vacant(&dest, &cancel)?;
        let leaf = dest
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Uncompressed MIFF steps need room for decoded tiles and prefer local staging on network mounts.
        let mut work = super::archivework::workhome::work_local_if_remote(
            parent,
            "combine",
            "combine",
            &leaf,
            || probe::initial_work_need(&ask.paths, &settings, &cancel),
        )
        .map_err(|e| e.msg)?;
        let staged = make(&ask, &settings, &mut work, &cancel, id, tx)?;
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        printtool::publish(&staged, &dest, &cancel)?;
        published.push(dest);
        convertbatch::progress(
            tx,
            "combine",
            id,
            ask.request_id,
            ask.paths.len() + 1,
            ask.paths.len() + 1,
            &published[0],
        );
        Ok(())
    })();
    convertbatch::finished(
        "combine",
        id,
        ask.request_id,
        &ask.paths
            .first()
            .map_or(String::new(), |p| p.exact_text().into_owned()),
        &published,
        outcome,
    )
}

#[cfg(test)]
#[path = "combine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "combine_raw_tests.rs"]
mod raw_tests;
