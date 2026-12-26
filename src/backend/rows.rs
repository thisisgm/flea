use crate::backend::aliases::Aliases;
use crate::backend::appicon;
use crate::backend::extclass;
use crate::backend::gvfsroot::gvfs_class;
use crate::backend::icons::{Names, ANY_EXECUTE_BIT};
use crate::backend::kind::Kinds;
use crate::backend::listing::Listing;
use crate::backend::meta::{thumbnailable, Meta};
use crate::backend::mime::Db;
use crate::backend::mountinfo;
#[path = "sync_emblems.rs"]
mod sync_emblems;
use crate::backend::tags;
use crate::backend::thumbspec::Thumbnailers;
use crate::json::write_escaped;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "rowkinds.rs"]
mod kinds;
use kinds::KindList;

// A row is a short name, two flags, three numbers and an icon name, so this rarely reallocates.
const ROW_BYTES_ESTIMATE: usize = 128;

enum BaseTable {
    Cached(Arc<mountinfo::MountTable>),
    Raw(String),
}

thread_local! {
    // The last window base's mount table, its link-resolved path and its class.
    static BASE_CLASS: RefCell<Option<(BaseTable, PathBuf, &'static str)>> = const { RefCell::new(None) };
}

// The link walk runs every answer, so a retargeted link or a new mount table classes afresh; an unchanged base skips statfs and sysfs.
fn base_class(base: &Path, body: &str) -> &'static str {
    if let Some(table) = crate::backend::iomount::cached_table_for(body) {
        return base_class_table(base, &table);
    }
    if let Some(class) = extclass::early_class(base, body) {
        return class;
    }
    let owned = extclass::resolved_in(base, body);
    BASE_CLASS.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((BaseTable::Raw(seen), at, class)) = &*last
            && seen == body
            && *at == owned
        {
            return *class;
        }
        #[cfg(test)]
        class_tests::CLASSED.with(|classed| classed.set(classed.get() + 1));
        let class = extclass::resolved_class(&owned, body);
        *last = Some((BaseTable::Raw(body.to_string()), owned, class));
        class
    })
}

fn base_class_table(base: &Path, table: &Arc<mountinfo::MountTable>) -> &'static str {
    if let Some(class) = extclass::early_class_in(base, table) {
        return class;
    }
    let owned = extclass::resolved_in_table(base, table);
    BASE_CLASS.with(|last| {
        let mut last = last.borrow_mut();
        if let Some((BaseTable::Cached(seen), at, class)) = &*last
            && Arc::ptr_eq(seen, table)
            && *at == owned
        {
            return *class;
        }
        #[cfg(test)]
        class_tests::CLASSED.with(|classed| classed.set(classed.get() + 1));
        let class = extclass::resolved_class_in(&owned, table);
        *last = Some((BaseTable::Cached(Arc::clone(table)), owned, class));
        class
    })
}

// The class the rows below read their tags by, so naming it on the listed line costs nothing more.
pub(crate) fn folder_class(base: &Path) -> &'static str {
    base_class_table(base, &mount_table(base))
}

// A gvfs path names its own class and reads no mount table; every other base takes the table this second already read.
fn mount_table(base: &Path) -> Arc<mountinfo::MountTable> {
    if gvfs_class(base).is_some() {
        mountinfo::MountTable::empty()
    } else {
        crate::backend::iomount::mount_table().unwrap_or_else(|_| mountinfo::MountTable::empty())
    }
}

pub(crate) fn empty_line(start: usize, ms: f64) -> String {
    format!(r#"{{"t":"rows","start":{start},"rows":[],"kinds":[],"ms":{ms:.3}}}"#)
}

// The rows a window asks for: the first index, and the cost of their stat pass in milliseconds.
pub(crate) struct Window {
    pub start: usize,
    pub ms: f64,
}

// The tables every row reads its type, icon and thumbnail from.
pub(crate) struct Services<'a> {
    pub mime: &'a Db,
    pub icons: &'a Names,
    pub aliases: &'a Aliases,
    pub thumbs: &'a Thumbnailers,
    pub kinds: &'a mut Kinds,
}

pub fn rows_line(
    base: &Path,
    l: &Listing,
    metas: &[Meta],
    window: Window,
    services: Services<'_>,
) -> String {
    let table = mount_table(base);
    rows_line_body(
        base,
        MountArg::Table(&table),
        l,
        metas,
        window,
        services,
        None,
    )
}

// The window against a mount table the caller read, so a test can stand an exFAT or btrfs mount where it cannot make one.
#[cfg(test)]
fn rows_line_in(
    base: &Path,
    body: &str,
    l: &Listing,
    metas: &[Meta],
    window: Window,
    services: Services<'_>,
) -> String {
    rows_line_body(base, MountArg::Body(body), l, metas, window, services, None)
}

pub(crate) fn rows_line_cached(
    base: &Path,
    body: &str,
    l: &Listing,
    metas: &[Meta],
    window: Window,
    services: Services<'_>,
    cache: &mut super::searchrowcache::Cache,
) -> String {
    rows_line_body(
        base,
        MountArg::Body(body),
        l,
        metas,
        window,
        services,
        Some(cache),
    )
}

enum MountArg<'a> {
    Table(&'a Arc<mountinfo::MountTable>),
    Body(&'a str),
}

fn rows_line_body(
    base: &Path,
    mounts: MountArg<'_>,
    l: &Listing,
    metas: &[Meta],
    window: Window,
    services: Services<'_>,
    mut cache: Option<&mut super::searchrowcache::Cache>,
) -> String {
    let Window { start, ms } = window;
    let Services {
        mime,
        icons,
        aliases,
        thumbs,
        kinds,
    } = services;
    let kind_revision = kinds.refresh();
    if let Some(cache) = cache.as_deref_mut() {
        cache.kind_revision(kind_revision);
    }
    // Field names stay one character: a window serialises on every scroll.
    let mut s = String::with_capacity(metas.len() * ROW_BYTES_ESTIMATE);
    let _ = write!(s, r#"{{"t":"rows","start":{start},"rows":["#);
    // Tags are read for exactly the rows a window emits, and never on a network or phone mount, where each read is a round trip.
    let class = match mounts {
        MountArg::Table(table) => base_class_table(base, table),
        MountArg::Body(body) => base_class(base, body),
    };
    let tag_ok = !matches!(class, "network" | "phone");
    // A type with no POSIX modes reports the mount's 0755 for every file, so its execute bits say nothing; Row.p keeps the reported mode.
    let gvfs_modes = crate::backend::gvfsroot::gvfs_modes_are_real(base);
    let mut device_modes = HashMap::new();
    let mut lexical_modes: HashMap<(u64, &str), bool> = HashMap::new();
    // Clamped like stat_range, so a stale start cannot panic the backend.
    let n = metas.len().min(l.len().saturating_sub(start));
    let mut kind_list = KindList::new();
    // One buffer for every row's path, and the devices this answer already found to hold no tags.
    let mut path = base.to_path_buf();
    let mut tagless: Vec<u64> = Vec::new();
    for (i, m) in metas[..n].iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let name = l.name(start + i);
        let hidden = hidden_field(l.spans[start + i]);
        // Files are reached by the exact path; the kind is read off the lossy spelling, where the extension is.
        let shown = flea::bytename::display(name);
        path.as_mut_os_string().clear();
        path.push(base);
        path.push(flea::bytename::text_path(name));
        if let Some((row, kind)) = cache.as_deref().and_then(|cache| cache.rendered(&path)) {
            let k = kind_list.word(kind);
            // Only the response-local kind index changes when a cached row moves to another window.
            let at = row.find(",\"k\":").expect("cached row kind") + 5;
            let end = at + row[at..].bytes().take_while(u8::is_ascii_digit).count();
            s.push_str(&row[..at]);
            let _ = write!(s, "{k}");
            s.push_str(&row[end..row.len() - 1]);
            s.push_str(hidden);
            s.push('}');
            continue;
        }
        let gvfs_modes = if name.contains('/') {
            crate::backend::gvfsroot::gvfs_modes_are_real(&path)
        } else {
            gvfs_modes
        };
        // The stat's dev names the filesystem through symlinks; unlisted devices cache lexical decisions by device and parent without another stat.
        let real_modes = gvfs_modes.unwrap_or_else(|| {
            device_modes
                .entry(m.dev)
                .or_insert_with(|| match mounts {
                    MountArg::Table(table) => mountinfo::modes_are_real_for_dev_in(m.dev, table),
                    MountArg::Body(body) => mountinfo::modes_are_real_for_dev(m.dev, body),
                })
                .unwrap_or_else(|| {
                    let parent = name.rfind('/').map_or("", |at| &name[..at.max(1)]);
                    *lexical_modes.entry((m.dev, parent)).or_insert_with(|| {
                        #[cfg(test)]
                        mount_tests::MODE_PATH_BUILDS.with(|builds| builds.set(builds.get() + 1));
                        match mounts {
                            MountArg::Table(table) => mountinfo::modes_are_real_in(&path, table),
                            MountArg::Body(body) => mountinfo::modes_are_real(&path, body),
                        }
                    })
                })
        });
        let is_dir = l.is_dir(start + i);
        // Looked up once and shared with the icon and the Kind text, because every one of them reads it.
        let mime_name = mime.lookup(&shown);
        // A directory or a special file is never thumbnailed, so the spec lookup is skipped for one; see AGENTS.md "Thumbnail requests".
        let can_thumb =
            thumbnailable(m.mode) && thumbs.listing_mime(&shown, mime_name, aliases).is_some();
        // Only a thumbnailable AppImage carries a, so Images mode can draw its own icon without admitting every executable.
        let appimage = if can_thumb && mime_name.is_some_and(|m| appicon::is_appimage(m, aliases)) {
            r#","a":true"#
        } else {
            ""
        };
        // Ordinary listings use the target for the icon; search results also expose its kind.
        let folder_icon = is_dir || m.target_is_dir;
        let directory = is_dir || (l.search_links && m.target_is_dir);
        let icon_mode = if real_modes {
            m.mode
        } else {
            m.mode & !ANY_EXECUTE_BIT
        };
        let icon = icons.icon_for(mime_name, folder_icon, icon_mode);
        let k = kind_list.of(folder_icon, mime_name, aliases, kinds);
        let row_at = s.len();
        s.push_str(r#"{"n":""#);
        write_escaped(&mut s, name);
        let _ = write!(
            s,
            r#"","d":{directory},"s":{},"m":{},"b":"#,
            m.size, m.mtime
        );
        match m.birth {
            Some(born) => {
                let _ = write!(s, "{born}");
            }
            None => s.push_str("null"),
        }
        // The icon is escaped like every other field: the escape is the contract, not an optimisation.
        let _ = write!(s, r#","p":{},"i":""#, m.mode);
        write_escaped(&mut s, icon);
        let _ = write!(s, r#"","t":{can_thumb},"k":{k}"#);
        if let Some(ino) = m.ino {
            let format = m.mode & super::meta::S_IFMT;
            let _ = write!(s, r#","source":"{}:{ino}:{format}""#, m.dev);
        }
        // Only a symlink carries a target, the same conditional shape v uses, and never both: a symlink's d is false.
        if !m.target.is_empty() {
            s.push_str(r#","l":""#);
            write_escaped(&mut s, &m.target);
            s.push('"');
        }
        // Only a directory carries its filesystem id, because only a directory can be a drop
        // destination: canDrop requires d true, so a file row's device would never be read. On the
        // 100k scale fixture, which holds no directories at all, this adds nothing whatsoever.
        if is_dir {
            let _ = write!(s, r#","v":{}"#, m.dev);
        }
        if tag_ok && !tagless.contains(&m.dev) {
            match tags::known_names(&path) {
                Ok(names) => write_tags(&mut s, &names),
                // One refusal speaks for the whole filesystem; device 0 is a row whose stat was lost.
                Err(tags::ENOTSUP) if m.dev != 0 => tagless.push(m.dev),
                Err(_) => {}
            }
            sync_emblems::append_row(&mut s, &path, m.dev, &mut tagless);
        }
        s.push_str(appimage);
        s.push_str(&super::outline::row_fields(l, start + i));
        s.push_str(if real_modes { "}" } else { r#","x":false}"# });
        if let Some(cache) = cache.as_deref_mut() {
            cache.remember(&path, &s[row_at..], &kind_list.words()[k]);
        }
        if !hidden.is_empty() {
            s.pop();
            s.push_str(hidden);
            s.push('}');
        }
    }
    s.push_str(r#"],"kinds":["#);
    write_quoted(&mut s, kind_list.words());
    let _ = write!(s, r#"],"ms":{ms:.3}}}"#);
    s
}

// Only a tagged row carries tg, its names in stored order and canonical case, the same conditional shape v and l use.
fn write_tags(out: &mut String, names: &[&str]) {
    if !names.is_empty() {
        out.push_str(r#","tg":["#);
        write_quoted(out, names);
        out.push(']');
    }
}

fn write_quoted(out: &mut String, words: &[impl AsRef<str>]) {
    for (at, word) in words.iter().enumerate() {
        out.push_str(if at == 0 { "\"" } else { ",\"" });
        write_escaped(out, word.as_ref());
        out.push('"');
    }
}

pub(super) fn hidden_field(span: super::listing::Span) -> &'static str {
    if span.rule_hidden() { r#","h":true"# } else { "" }
}

// A directory has no MIME type in this model, so its Kind is one hardcoded string, see docs/protocol.md "rows".
// A name no glob matched, and a type with no comment of its own, are both "a kind nothing here can
// describe". They read as Data rather than as an icon name, because an icon name is an internal
// string and the Kind column is a human description. Data is the canvas's own word for it.
pub const UNKNOWN_KIND: &str = "Data";

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "rows_mount_tests.rs"]
mod mount_tests;

#[cfg(test)]
#[path = "rows_class_tests.rs"]
mod class_tests;

#[cfg(test)]
#[path = "rows_link_tests.rs"]
mod link_tests;

#[cfg(test)]
#[path = "rows_thumbnail_tests.rs"]
mod thumbnail_tests;

#[cfg(test)]
#[path = "rows_text_tests.rs"]
mod text_tests;

#[cfg(test)]
#[path = "rows_visibility_tests.rs"]
mod visibility_tests;
