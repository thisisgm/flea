use super::super::{listing::Listing, mime::Db};
use crate::json::{field_bool, field_str_array};
use foldhash::quality::RandomState;
use std::collections::HashSet;
use std::ffi::CString;

type FastSet = HashSet<String, RandomState>;

const STACK_EXT: usize = 64;
const FNM_CASEFOLD: i32 = 1 << 4;
unsafe extern "C" {
    fn fnmatch(
        pattern: *const std::os::raw::c_char,
        name: *const std::os::raw::c_char,
        flags: i32,
    ) -> i32;
}

#[cfg(test)]
thread_local! {
    static FNMATCH_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_fnmatch_calls() {
    FNMATCH_CALLS.with(|calls| calls.set(0));
}

#[cfg(test)]
pub(crate) fn fnmatch_calls() -> usize {
    FNMATCH_CALLS.with(|calls| calls.get())
}

fn fnmatch_one(glob: &CString, name: &CString) -> bool {
    #[cfg(test)]
    FNMATCH_CALLS.with(|calls| calls.set(calls.get() + 1));
    // SAFETY: `glob` and `name` are live `CString` references for the duration of the
    // `fnmatch` call, so both pointers are valid, non-null, and NUL-terminated.
    unsafe { fnmatch(glob.as_ptr(), name.as_ptr(), FNM_CASEFOLD) == 0 }
}

// Plain "*.ext" with a single pure-ASCII literal extension can be checked in a hash set.
fn plain_ext(glob: &str) -> Option<String> {
    let ext = glob.strip_prefix("*.")?;
    if ext.is_empty()
        || !ext.is_ascii()
        || ext
            .bytes()
            .any(|b| matches!(b, b'*' | b'?' | b'[' | b']' | b'\\' | b'.' | 0))
    {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub(crate) struct FileFilter {
    plain_exts: FastSet,
    max_ext_len: usize,
    // Kept for non-ASCII extensions (e.g. U+212A matching *.k in UTF-8 locales) so fnmatch semantics stay exact.
    plain_globs: Vec<CString>,
    globs: Vec<CString>,
    exact_mimes: FastSet,
    wild_mime_types: FastSet,
    wild_mime_prefixes: Vec<String>,
    directories: bool,
}

impl FileFilter {
    pub(crate) fn from_line(line: &str) -> Option<Self> {
        let mut plain_exts = FastSet::default();
        let mut max_ext_len = 0usize;
        let mut plain_globs = Vec::new();
        let mut globs = Vec::new();
        for glob in field_str_array(line, "pickerGlobs") {
            let Ok(cglob) = CString::new(glob.as_str()) else {
                continue;
            };
            if let Some(ext) = plain_ext(&glob) {
                max_ext_len = max_ext_len.max(ext.len());
                if plain_exts.insert(ext) {
                    plain_globs.push(cglob);
                }
            } else {
                globs.push(cglob);
            }
        }
        let mut exact_mimes = FastSet::default();
        let mut wild_mime_types = FastSet::default();
        let mut wild_mime_prefixes = Vec::new();
        for wanted in field_str_array(line, "pickerMimes") {
            if let Some(prefix) = wanted.strip_suffix("/*") {
                if prefix.contains('/') {
                    wild_mime_prefixes.push(format!("{prefix}/"));
                } else {
                    wild_mime_types.insert(prefix.to_string());
                }
            }
            exact_mimes.insert(wanted);
        }
        let directories = field_bool(line, "pickerDirectories");
        let has_rules = !plain_exts.is_empty() || !globs.is_empty() || !exact_mimes.is_empty();
        (directories || has_rules).then_some(Self {
            plain_exts,
            max_ext_len,
            plain_globs,
            globs,
            exact_mimes,
            wild_mime_types,
            wild_mime_prefixes,
            directories,
        })
    }

    pub(crate) fn directories_only(&self) -> bool {
        self.directories
    }

    fn matches_plain_ext(&self, ext: &str) -> bool {
        if ext.len() > self.max_ext_len {
            return false;
        }
        let mut buf = [0u8; STACK_EXT];
        if let Some(slot) = buf.get_mut(..ext.len()) {
            slot.copy_from_slice(ext.as_bytes());
            slot.make_ascii_lowercase();
            if let Ok(lower) = std::str::from_utf8(slot) {
                return self.plain_exts.contains(lower);
            }
        }
        self.plain_exts.contains(&ext.to_ascii_lowercase())
    }

    fn matches_globs(&self, name: &str) -> bool {
        if self.plain_exts.is_empty() && self.globs.is_empty() {
            return false;
        }
        // Match CString::new(name): any NUL byte (including bytename exact tails) never matches a glob.
        if name.as_bytes().contains(&0) {
            return false;
        }
        let mut non_ascii_ext = false;
        if !self.plain_exts.is_empty()
            && let Some((_, ext)) = name.rsplit_once('.')
        {
            if ext.is_ascii() {
                if self.matches_plain_ext(ext) {
                    return true;
                }
            } else {
                non_ascii_ext = true;
            }
        }
        if self.globs.is_empty() && !non_ascii_ext {
            return false;
        }
        CString::new(name).is_ok_and(|cname| {
            (non_ascii_ext && self.plain_globs.iter().any(|glob| fnmatch_one(glob, &cname)))
                || self.globs.iter().any(|glob| fnmatch_one(glob, &cname))
        })
    }

    fn matches_mimes(&self, name: &str, db: &Db) -> bool {
        if self.exact_mimes.is_empty() {
            return false;
        }
        db.lookup(name).is_some_and(|mime| {
            self.exact_mimes.contains(mime)
                || (!self.wild_mime_types.is_empty()
                    && mime
                        .split_once('/')
                        .is_some_and(|(prefix, _)| self.wild_mime_types.contains(prefix)))
                || self
                    .wild_mime_prefixes
                    .iter()
                    .any(|prefix| mime.starts_with(prefix))
        })
    }

    pub(crate) fn keeps(&self, name: &str, directory: bool, db: &Db) -> bool {
        directory
            || (!self.directories
                && ((self.plain_exts.is_empty()
                    && self.globs.is_empty()
                    && self.exact_mimes.is_empty())
                    || self.matches_globs(name)
                    || self.matches_mimes(name, db)))
    }

    pub(crate) fn retain(&self, listing: &mut Listing, db: &Db) {
        let names = &listing.names;
        // Keep every symlink: d_type identifies links without statting their targets outside the viewport.
        listing.spans.retain(|span| {
            span.is_symlink()
                || self.keeps(
                    &names[span.off as usize..span.off as usize + span.len as usize],
                    span.is_dir,
                    db,
                )
        });
        // retain leaves the removed slots' room behind; the names stay, since the kept spans index into them.
        listing.trim();
    }
}

pub fn filter_listing(listing: &mut Listing, db: &Db, line: &str) {
    if let Some(filter) = FileFilter::from_line(line) {
        filter.retain(listing, db);
    }
}

#[cfg(test)]
#[path = "picker_filter_tests.rs"]
mod tests;
