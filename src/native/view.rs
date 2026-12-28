//! What the window is looking at: the folder, its order, which rows are unfolded, and the listing itself.
use super::listing::{Listing, Order};
use super::platform::{path_key, Os, Platform};
use super::wire::Out;
use crate::json::write_escaped;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 12;
/// The least a `rows` line carries, whatever a request asks.
const MIN_FIRST: usize = 80;

/// A folder and how to read it: everything a listing thread needs, detached from the view.
#[derive(Clone, Default)]
pub struct Scope {
    pub wire: String,
    pub dir: Option<PathBuf>,
    pub hidden: bool,
    pub order: Order,
    /// Unfolded folders by path key.
    pub unfolded: BTreeMap<String, PathBuf>,
    pub flat: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Folder,
    /// Search results or a list of paths: not what `read` on the scope would answer.
    Gathered,
}

#[derive(Default)]
pub struct Loaded {
    pub rows: Listing,
    pub open: Vec<String>,
}

impl Scope {
    pub fn at(wire: &str) -> Self {
        let mut scope = Self::default();
        scope.go(wire);
        scope
    }

    /// Moves to another folder, taking either spelling of a path.
    pub fn go(&mut self, wire: &str) {
        self.dir = Os::to_native(wire);
        self.wire = match &self.dir {
            None => "/".into(),
            // The window matches replies against the text it sent, so that text is what it gets back.
            Some(_) if wire.starts_with('/') => wire.into(),
            Some(dir) => Os::to_wire(dir),
        };
    }

    pub fn load(&self) -> io::Result<Loaded> {
        let mut buffer = <Os as Platform>::Buffer::default();
        let mut rows = Listing::read_with(self.dir.as_deref(), self.hidden, &mut buffer)?;
        rows.sort(self.order);
        let mut loaded = Loaded::default();
        let Some(dir) = self
            .dir
            .as_deref()
            .filter(|dir| !self.flat && self.unfolds(dir))
        else {
            loaded.rows = rows;
            return Ok(loaded);
        };
        self.unfold(&mut loaded, dir, "", &rows, 0, &mut buffer);
        Ok(loaded)
    }

    fn unfolds(&self, dir: &Path) -> bool {
        self.unfolded
            .values()
            .any(|path| super::tree::within(path, dir))
    }

    fn unfold(
        &self,
        into: &mut Loaded,
        dir: &Path,
        prefix: &str,
        rows: &Listing,
        depth: usize,
        buffer: &mut <Os as Platform>::Buffer,
    ) {
        for at in 0..rows.len() {
            let name = rows.name(at).unwrap_or_default();
            let rel = format!("{prefix}{name}");
            into.rows.push_from(rows, at, &rel);
            let path = dir.join(name);
            if !rows.is_dir(at)
                || depth >= MAX_DEPTH
                || !self.unfolded.contains_key(&path_key(&path))
            {
                continue;
            }
            if let Ok(mut inner) = Listing::read_with(Some(&path), self.hidden, buffer) {
                inner.sort(self.order);
                self.unfold(into, &path, &format!("{rel}/"), &inner, depth + 1, buffer);
            }
            into.open.push(rel);
        }
    }
}

#[derive(Default)]
pub struct View {
    pub scope: Scope,
    pub source: Source,
    pub rows: Listing,
    pub open: Vec<String>,
    /// Counts every listing sent, so a request can name the one it was made against.
    pub id: usize,
}

impl View {
    /// Swaps in new rows; the old ones come back so they are freed outside any lock.
    pub fn show(&mut self, source: Source, loaded: Loaded) -> Listing {
        self.source = source;
        self.open = loaded.open;
        std::mem::replace(&mut self.rows, loaded.rows)
    }

    pub fn path(&self, row: usize) -> Option<PathBuf> {
        let name = self.rows.name(row)?;
        match &self.scope.dir {
            Some(_) if name.starts_with('/') => Os::to_native(name),
            Some(dir) if name.contains('/') => Some(
                name.split('/')
                    .fold(dir.clone(), |path, part| path.join(part)),
            ),
            Some(dir) => Some(dir.join(name)),
            None => Os::to_native(&format!("/{}", name.trim_start_matches('/'))),
        }
    }

    pub fn paths(&self, rows: &[usize]) -> Vec<PathBuf> {
        rows.iter().filter_map(|&row| self.path(row)).collect()
    }

    /// The `listed` line and the first `rows` line, in one write.
    pub fn announce(
        &mut self,
        out: &Out,
        first: usize,
        generation: Option<u64>,
        picker: Option<u64>,
    ) {
        self.id += 1;
        let mut lines = String::from(r#"{"t":"listed","path":""#);
        write_escaped(&mut lines, &self.scope.wire);
        let _ = write!(lines, r#"","n":{},"w":true,"class":"""#, self.rows.len());
        for (key, value) in [("gen", generation), ("pickerGen", picker)] {
            if let Some(value) = value {
                let _ = write!(lines, r#","{key}":{value}"#);
            }
        }
        for (at, name) in self.open.iter().enumerate() {
            lines.push_str(if at == 0 {
                r#","open":[{"n":""#
            } else {
                r#",{"n":""#
            });
            write_escaped(&mut lines, name);
            lines.push_str(r#"","w":true}"#);
        }
        if !self.open.is_empty() {
            lines.push(']');
        }
        lines.push_str("}\n");
        self.rows
            .write_rows(&mut lines, 0, first.max(MIN_FIRST), self.id);
        out.raw(&lines);
    }
}
