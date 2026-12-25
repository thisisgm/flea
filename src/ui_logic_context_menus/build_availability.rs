use super::super::{airdrop, entry::Brand, flyouts, inventory::Spec, rows};
use super::{Context, Entry, Id, Kind, Peer, Text, S_IFDIR, S_IFMT};

fn count_label(e: &mut Entry, count: usize, many: &'static str) {
    if count > 1 {
        e.label = Some(Text::Count(many, count as i64));
    }
}

fn provider(e: &mut Entry, brand: Brand, peers: &[Peer], reading: bool) {
    e.brand = Some(brand);
    e.glyph = None;
    e.submenu = Some(
        peers
            .iter()
            .map(|peer| {
                let mut entry = Entry::leaf(peer.id.clone(), Text::Data(peer.label.clone()));
                if brand == Brand::Tailscale {
                    entry.glyph = Some("server");
                }
                entry
            })
            .collect(),
    );
    e.disabled = reading || peers.is_empty();
    e.pending = reading;
    // A provider that cannot answer reads red with no state word, so the menu keeps its size (GM 2026-10-29).
    e.errored = e.disabled && !reading;
}

pub(super) fn available(e: &mut Entry, spec: &Spec, p: &Context, kind: Kind) -> bool {
    if kind == Kind::Rail {
        return p
            .rail
            .as_ref()
            .is_some_and(|rail| rows::available_rail(spec.id, rail));
    }
    let count = p.selection_count;
    let action = spec.action;
    if kind == Kind::Place && action == "renameFavourite" {
        return p.place_favourite;
    }
    if kind == Kind::Place && (action == "addFavourite" || action == "removeFavourite") {
        return (action == "removeFavourite") == p.place_favourite;
    }
    let is_dir = p.row_mode & S_IFMT == S_IFDIR;
    // Only a folder can be a favourite, so a file or a wider selection hides the row rather than dimming it.
    if action == "addFavourite" && kind == Kind::File && (count != 1 || !is_dir) {
        return false;
    }
    if action == "paste" {
        e.disabled = !p.clipboard_available
            && !p.clipboard_image_available
            && !p.clipboard_text_available
            && !p.clipboard_watch_failed;
    }
    if action == "showOriginal" && !p.row_is_symlink {
        return false;
    }
    // Paste As shows only while files are on the clipboard and the filesystem holds links.
    if action == "pasteAs" {
        if !p.can_link || !p.clipboard_available {
            return false;
        }
        e.submenu = Some(rows::paste_as_entries());
    }
    if action == "copyAs" {
        if kind == Kind::Place {
            e.id = Id::Borrowed("copypath");
            e.action = Id::Borrowed("copypath");
            e.label = Some(Text::Key("menu.row.copy_path"));
        } else {
            e.submenu = Some(rows::flyout_leaves("copyAs", p.recent));
        }
    }
    if (action == "run" || action == "openAsText") && (count != 1 || is_dir) {
        return false;
    }
    if action == "print" {
        if !p.printable || count == 0 {
            return false;
        }
        count_label(e, count, "menu.row.print_many");
    }
    if action == "duplicate" && count != 1 {
        return false;
    }
    if action == "properties" {
        e.disabled = count != 1;
    }
    if action == "rename" {
        e.disabled = count < 1;
        count_label(e, count, "menu.row.rename_many");
    }
    if action == "permissions" {
        let permission = rows::permissions_entry(p.row_mode, count, &p.selection_modes);
        e.disabled = permission.disabled;
        e.errored = permission.errored;
        e.hint = permission.hint;
    }
    if action == "makeExecutable"
        && !rows::can_make_executable(p.row_mode, count, p.has_shebang, p.cursor_is_target)
    {
        return false;
    }
    if action == "compare" && !rows::can_compare(p.compare_kinds.as_deref()) {
        return false;
    }
    if action == "runScript" {
        if p.scripts.is_empty() {
            return false;
        }
        e.submenu = Some(
            p.scripts
                .iter()
                .map(|s| Entry::leaf(s.id.clone(), Text::Data(s.label.clone())))
                .collect(),
        );
    }
    if action == "compress" {
        if p.archive_formats.is_empty() {
            return false;
        }
        e.submenu = Some(rows::compress_entries(&p.archive_formats));
    }
    if action == "trash" && !p.can_trash {
        return false;
    }
    // Pasted text only opens the path it names, so a folder nobody can write still takes it.
    let opens = action == "paste" && p.clipboard_text_available;
    // Paste may land in a folder opened in place, whose own answer then stands.
    let writable = match action {
        "paste" | "pasteAs" => p.paste_writable.unwrap_or(p.dir_writable),
        _ => p.dir_writable,
    };
    if !writable
        && !opens
        && [
            "newFolder",
            "newFile",
            "paste",
            "pasteAs",
            "duplicate",
            "rename",
            "trash",
            "deletePermanently",
        ]
        .contains(&action)
    {
        e.disabled = true;
    }
    if action == "tags" {
        // A read of the selection's tag states replaces these leaves where its owner supplies them.
        e.submenu = Some(p.tag_submenu.clone().unwrap_or_else(flyouts::tag_entries));
    }
    if action == "extract" && !rows::extract_entry(e, p, count) {
        return false;
    }
    // Convert takes one image, one PDF, one office document or a selection of images only.
    if action == "convert"
        && !(p.can_convert
            && count >= 1
            && (if count == 1 {
                p.row_is_image || p.row_is_document
            } else {
                p.selection_images == count
            }))
    {
        return false;
    }
    if action == "combineImages" && !(p.can_convert && count >= 2 && p.selection_images == count) {
        return false;
    }
    if action == "flashDrive"
        && (count != 1 || !rows::is_disk_image(&p.row_name, &p.flash_zip_member))
    {
        return false;
    }
    if action == "openWith" {
        if count == 1 && p.open_with_loaded && !p.open_with_late && p.open_with_apps.is_empty() {
            return false;
        }
        e.submenu = Some(flyouts::open_with_entries(&p.open_with_apps, count == 1));
        e.disabled = count == 0 || (count > 1 && p.open_with_apps.is_empty());
    }
    if action == "sendRclone" {
        if p.rclone_remotes.is_empty() {
            return false;
        }
        e.submenu = Some(flyouts::rclone_entries(&p.rclone_remotes));
    }
    if action == "taildrop" {
        if !p.taildrop_installed {
            return false;
        }
        // A folder takes no Taildrop peer, as v0.3.12 MenuContext.js empties them off a file row.
        let peers: &[Peer] = if p.row_is_file {
            &p.taildrop_peers
        } else {
            &[]
        };
        provider(e, Brand::Tailscale, peers, p.taildrop_refreshing);
        // Menu.js submenuGlyph: a Taildrop peer is a machine, so its row draws the server mark.
        for leaf in e.submenu.iter_mut().flatten() {
            leaf.glyph = Some(rows::submenu_glyph(action));
        }
    }
    if action == "flux" {
        if !p.flux_installed {
            return false;
        }
        super::super::flux::assign(e, p);
    }
    if action == "airdrop" {
        if !p.airdrop_installed {
            return false;
        }
        e.brand = Some(Brand::AirDrop);
        e.glyph = None;
        e.submenu = Some(airdrop::flyout(p.airdrop_on, &p.airdrop_devices));
    }
    if action == "localsend" {
        if !p.localsend_installed {
            return false;
        }
        // The row is a leaf: clicking it opens the card, which then owns discovery and the pick.
        e.brand = Some(Brand::LocalSend);
        e.glyph = None;
        e.submenu = None;
        e.disabled = false;
        e.pending = false;
        e.errored = false;
    }
    if action == "dropbox" || action == "sharelink" {
        if !p.dropbox_installed
            || (if action == "dropbox" {
                p.row_in_dropbox
            } else {
                !p.row_in_dropbox
            })
        {
            return false;
        }
        e.disabled = p.dropbox_refreshing || p.dropbox_path.is_empty();
        if action == "dropbox" {
            e.brand = Some(Brand::Dropbox);
            e.glyph = None;
        }
        e.pending = p.dropbox_refreshing;
        e.errored = e.disabled && !p.dropbox_refreshing;
    }
    if action == "sort" {
        e.submenu = Some(rows::sort_entries(p.has_folder_sort, &p.sort_by));
    }
    if action == "updateFlea" {
        if p.update_version.is_empty() {
            return false;
        }
        e.hint = Some(Text::Data(p.update_version.clone()));
        e.hint_square = true;
    }
    if action == "toggleHidden" {
        let (label, glyph) = rows::hidden_row(p.show_hidden);
        e.label = Some(Text::Key(label));
        e.glyph = Some(glyph);
    }
    if action == "toggleLangMarks" {
        e.label = Some(Text::Key(rows::code_icons_label(p.lang_marks)));
    }
    if action == "extThumbs" {
        return rows::ext_thumbs_entry(e, &p.storage_class, p.thumbs);
    }
    if action == "restoreAll" || action == "emptyTrash" {
        e.disabled = p.trash_total <= 0 || p.busy;
    }
    if ["trash", "deletePermanently", "emptyTrash"].contains(&action) {
        e.danger = true;
    }
    true
}
