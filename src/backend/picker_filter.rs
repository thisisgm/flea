use super::super::{listing::Listing, mime::Db};
use crate::json::{field_bool, field_str_array};
use std::ffi::CString;

const FNM_CASEFOLD: i32 = 1 << 4;
unsafe extern "C" {
    fn fnmatch(
        pattern: *const std::os::raw::c_char,
        name: *const std::os::raw::c_char,
        flags: i32,
    ) -> i32;
}

fn matches(name: &str, globs: &[CString], mimes: &[String], db: &Db) -> bool {
    CString::new(name).is_ok_and(|name| {
        globs
            .iter()
            .any(|glob| unsafe { fnmatch(glob.as_ptr(), name.as_ptr(), FNM_CASEFOLD) == 0 })
    }) || (!mimes.is_empty()
        && db.lookup(name).is_some_and(|mime| {
            mimes.iter().any(|wanted| {
                wanted == mime
                    || wanted
                        .strip_suffix("/*")
                        .is_some_and(|prefix| mime.starts_with(&format!("{}/", prefix)))
            })
        }))
}
pub(crate) struct FileFilter {
    globs: Vec<CString>,
    mimes: Vec<String>,
    directories: bool,
}

impl FileFilter {
    pub(crate) fn from_line(line: &str) -> Option<Self> {
        let globs: Vec<_> = field_str_array(line, "pickerGlobs")
            .into_iter()
            .filter_map(|glob| CString::new(glob).ok())
            .collect();
        let mimes = field_str_array(line, "pickerMimes");
        let directories = field_bool(line, "pickerDirectories");
        (directories || !globs.is_empty() || !mimes.is_empty()).then_some(Self {
            globs,
            mimes,
            directories,
        })
    }

    pub(crate) fn directories_only(&self) -> bool {
        self.directories
    }

    pub(crate) fn keeps(&self, name: &str, directory: bool, db: &Db) -> bool {
        directory
            || (!self.directories
                && ((self.globs.is_empty() && self.mimes.is_empty())
                    || matches(name, &self.globs, &self.mimes, db)))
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
