//! What each folder open in place answered beside its rows, as the listed line carries it.
use crate::backend::listing::Listing;
use std::path::Path;

/// What reading a folder open in place answered beside its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub writable: bool,
    pub identity: Option<(u64, u64)>,
}

// Sample output: {"t":"listed","n":3,"read":0.000,"sort":0.000,"v":1,"w":true,"path":"/d","open":[{"n":"A","w":false,"dev":1,"ino":9}]}
pub fn with_open(listed: String, listing: &Listing) -> String {
    if listing.outline_open.is_empty() {
        return listed;
    }
    let folders: Vec<String> = listing
        .outline_open
        .iter()
        .map(|(name, folder)| {
            let identity = folder.identity.map_or_else(String::new, |(dev, ino)| {
                format!(r#","dev":{dev},"ino":{ino}"#)
            });
            let (name, writable) = (crate::json::escape(name), folder.writable);
            format!(r#"{{"n":"{name}","w":{writable}{identity}}}"#)
        })
        .collect();
    let body = listed.strip_suffix('}').unwrap_or(&listed);
    format!(r#"{body},"open":[{}]}}"#, folders.join(","))
}

pub fn watched(listing: &Listing, base: &Path, path: &Path) -> bool {
    path == base
        || path
            .strip_prefix(base)
            .ok()
            .and_then(Path::to_str)
            .is_some_and(|name| listing.outline_open.contains_key(name))
}
