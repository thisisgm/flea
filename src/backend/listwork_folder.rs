// Reuse the sorted local folder across search answers while its scan is still current.
use super::Job;
use crate::backend::{
    iomount::ListOut,
    listing::Listing,
    state::{Held, State},
};
use std::path::Path;
use std::sync::Arc;

#[path = "folderwatch.rs"]
mod folderwatch;
pub(in crate::backend) use folderwatch::FolderWatch;

#[derive(Debug, PartialEq, Eq)]
struct Options {
    by: String,
    non_default: Vec<&'static str>,
    hidden: bool,
}

impl Options {
    // Sample input: {"c":"list","by":"name","desc":false,"foldersFirst":true,"groupByKind":false,
    // "hiddenLast":false,"outlinePaths":[],"pickerGlobs":[],"pickerMimes":[]}
    fn from_job(job: &Job) -> Option<Self> {
        let value = crate::jsondoc::parse(&job.line).ok()?;
        let by = value.get("by").and_then(|by| by.as_str()).unwrap_or("name");
        // These orders depend on names and entry kinds. Size may depend on a whole subtree.
        if !matches!(by, "name" | "kind" | "extension")
            || crate::json::field_bool(&job.line, "pickerDirectories")
            || ["outlinePaths", "pickerGlobs", "pickerMimes"]
                .into_iter()
                .any(|key| !crate::json::field_str_array(&job.line, key).is_empty())
        {
            return None;
        }
        let non_default = [
            ("desc", false),
            ("foldersFirst", true),
            ("groupByKind", false),
            ("hiddenLast", false),
        ]
        .into_iter()
        .filter_map(|(key, default)| {
            let enabled = value
                .get(key)
                .and_then(|item| item.as_bool())
                .unwrap_or(default);
            (enabled != default).then_some(key)
        })
        .collect();
        Some(Self {
            by: by.into(),
            non_default,
            hidden: job.hidden,
        })
    }
}

#[derive(Debug)]
struct Guard {
    options: Options,
    folder: FolderWatch,
}

#[derive(Clone, Debug)]
pub(in crate::backend) struct Stamp {
    guard: Arc<Guard>,
    writable: bool,
    pub(super) generation: u64,
}

impl Stamp {
    pub(super) fn arm(job: &Job) -> Option<Self> {
        let options = Options::from_job(job)?;
        let folder = FolderWatch::arm(&flea::bytename::view(&job.path))?;
        Some(Self {
            guard: Arc::new(Guard { options, folder }),
            writable: false,
            generation: 0,
        })
    }

    pub(super) fn attach(stamp: Option<Self>, listed: &mut ListOut) {
        if let Some(mut stamp) = stamp {
            stamp.writable = listed.writable;
            listed.listing.search_reset = Some(stamp);
        }
    }

    fn fresh(&self, path: &Path) -> bool {
        self.guard.folder.unchanged(path)
    }
}

// While the folder is visible, the arena lives in State. A result list moves it here until reset.
pub(in crate::backend) struct Folder {
    stamp: Stamp,
    listing: Option<Listing>,
}

fn take(st: &mut State) -> Option<Folder> {
    let session = st.search_session.as_mut()?;
    if let Some(folder) = session.folder_listing.take() {
        return Some(folder);
    }
    if st.held != Held::List || st.base != session.folder {
        return None;
    }
    let stamp = st.listing.search_reset.take()?;
    if stamp.generation != st.generation || stamp.guard.options.hidden != session.hidden {
        return None;
    }
    Some(Folder {
        stamp,
        listing: None,
    })
}

pub(in crate::backend) fn replace(st: &mut State, listing: Listing) {
    let folder = take(st);
    let old = std::mem::replace(&mut st.listing, listing);
    if let Some(mut folder) = folder {
        if folder.listing.is_none() && folder.stamp.generation == st.generation {
            folder.listing = Some(old);
        }
        st.search_session.as_mut().unwrap().folder_listing = Some(folder);
    }
}

pub(super) fn adopt(st: &mut State) {
    if let Some(session) = &mut st.search_session {
        session.folder_listing = st.listing.search_reset.take().map(|mut stamp| {
            stamp.generation = st.generation;
            Folder {
                stamp,
                listing: None,
            }
        });
    }
}

pub(super) fn restore(st: &mut State, job: &Job) -> Option<ListOut> {
    let scan = job.session?;
    let base = flea::bytename::view(&job.path);
    let session = st.search_session.as_ref()?;
    if session.folder != *base || session.last_answered_gen != scan.r#gen {
        return None;
    }
    let mut folder = take(st)?;
    let stamp = &folder.stamp;
    if stamp.guard.options != Options::from_job(job)? || !stamp.fresh(&base) {
        return None;
    }
    let listing = match &folder.listing {
        Some(listing) => listing,
        None if stamp.generation == st.generation && st.base == *base => &st.listing,
        None => return None,
    };
    let select = crate::json::field_str(&job.line, "select");
    let first_start = listing.first_start(&base, select.as_deref(), job.first);
    let (first_metas, first_ms) =
        crate::backend::meta::stat_range(&base, listing, first_start, job.first);
    if !stamp.fresh(&base) {
        return None;
    }
    let mut listing = folder
        .listing
        .take()
        .unwrap_or_else(|| std::mem::replace(&mut st.listing, Listing::with_reserve(0, 0)));
    let (dev, writable) = (stamp.guard.folder.device(), stamp.writable);
    listing.search_reset = Some(folder.stamp);
    Some(ListOut {
        listing,
        read_ms: 0.0,
        sort_ms: 0.0,
        sized: Vec::new(),
        known: None,
        dev,
        writable,
        first_metas,
        first_start,
        first_ms,
        watch_wd: -1,
        watch_mount: Default::default(),
    })
}

#[cfg(test)]
#[path = "listwork_folder_tests.rs"]
mod tests;
