//! Renames a selection at once. Names that swap or cycle go through temporaries, and a failure part way
//! puts back everything already renamed.
use super::platform::{path_key, Os, Platform};
use super::undo::Step;
use super::wire::error_line;
use std::collections::HashSet;
use std::path::PathBuf;

const TEMP_PREFIX: &str = ".flea-bulk-";

pub fn run(paths: &[PathBuf], names: &[&str]) -> (String, Vec<Step>) {
    match rename(paths, names) {
        Ok((steps, done, unchanged)) => (
            format!(r#"{{"t":"bulkrenamed","ok":{done},"unchanged":{unchanged}}}"#),
            steps,
        ),
        Err(message) => (error_line("bulkrename", "", &message), Vec::new()),
    }
}

fn rename(paths: &[PathBuf], names: &[&str]) -> Result<(Vec<Step>, usize, usize), String> {
    let refuse = |text: &str| Err(text.to_string());
    if paths.is_empty() || paths.len() != names.len() {
        return refuse("Bulk rename needs the same number of names as items.");
    }
    let Some(parent) = paths[0].parent() else {
        return refuse("Bulk rename works in one folder at a time.");
    };
    let mut sources = HashSet::new();
    for path in paths {
        if path.parent() != Some(parent) {
            return refuse("Bulk rename works in one folder at a time.");
        }
        if !sources.insert(path_key(path)) {
            return refuse("Bulk rename needs unique paths.");
        }
        if path.symlink_metadata().is_err() {
            return refuse("Bulk rename refused: a selected item disappeared.");
        }
    }
    let mut targets = HashSet::new();
    let mut plan: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (src, name) in paths.iter().zip(names) {
        if !Os::valid_leaf(name) {
            return refuse(
                "Bulk rename refused: a name contains characters this system does not allow.",
            );
        }
        let dst = parent.join(name);
        let key = path_key(&dst);
        if dst != *src && !sources.contains(&key) && dst.symlink_metadata().is_ok() {
            return refuse("Bulk rename refused: a destination already exists.");
        }
        if !targets.insert(key) {
            return refuse("Bulk rename refused: two destination names collide.");
        }
        if dst != *src {
            plan.push((src.clone(), dst));
        }
    }
    let unchanged = paths.len() - plan.len();

    let mut steps: Vec<Step> = Vec::new();
    let mut go = |from: PathBuf, to: PathBuf| match std::fs::rename(&from, &to) {
        Ok(()) => {
            steps.push(Step::Moved { from, to });
            Ok(())
        }
        Err(error) => {
            for step in steps.drain(..).rev() {
                if let Step::Moved { from, to } = step {
                    let _ = std::fs::rename(to, from);
                }
            }
            Err(format!("Bulk rename failed: {}: {error}", from.display()))
        }
    };
    let mut serial = 0u32;
    for (src, _) in &mut plan {
        if targets.contains(&path_key(src)) {
            let temp = loop {
                serial += 1;
                let temp = parent.join(format!("{TEMP_PREFIX}{}-{serial}", std::process::id()));
                if temp.symlink_metadata().is_err() {
                    break temp;
                }
            };
            go(src.clone(), temp.clone())?;
            *src = temp;
        }
    }
    let done = plan.len();
    for (src, dst) in plan {
        go(src, dst)?;
    }
    Ok((steps, done, unchanged))
}
