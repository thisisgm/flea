use super::build::listing_entries;
use super::build_tests::st;
use super::inventory::{effective_hidden, SHIPPED_HIDDEN};
use super::rows::is_hidden;
use super::testkit::*;

#[test]
fn optional_rows_and_counts() {
    let i18n = english();
    let all = listing_entries(&st(|p| {
        p.hidden.clear();
        p.clipboard_available = true;
        p.row_is_symlink = true;
        p.has_shebang = true;
        p.cursor_is_target = true
    }));
    check(
        "stored delete id reaches permanent deletion action",
        entry(&all, "deletePermanently").unwrap().id.as_ref(),
        "delete",
    );
    check(
        "all optional file controls exist",
        [
            "openWith",
            "moveTo",
            "copyTo",
            "properties",
            "permissions",
            "makeExecutable",
            "copyAs",
            "showOriginal",
            "pasteAs",
            "openTerminal",
        ]
        .iter()
        .all(|a| entry(&all, a).is_some()),
        true,
    );
    check(
        "while Invert selection lives on the background menu",
        entry(
            &listing_entries(&st(|p| {
                p.has_row = false;
                p.hidden.clear()
            })),
            "invertSelection",
        )
        .is_some(),
        true,
    );
    check(
        "Show original draws the link mark in the open group",
        entry(
            &listing_entries(&st(|p| {
                p.hidden.clear();
                p.row_is_symlink = true
            })),
            "showOriginal",
        )
        .unwrap()
        .glyph,
        Some("symlink"),
    );
    check(
        "permanent deletion carries danger role",
        entry(&all, "deletePermanently").unwrap().danger,
        true,
    );
    let share = listing_entries(&st(|p| {
        p.hidden.clear();
        p.can_trash = false
    }));
    check(
        "a file on an SMB share is not offered Move to Trash",
        entry(&share, "trash").is_none(),
        true,
    );
    check(
        "while Delete permanently, which the share can do, stays and stays enabled",
        entry(&share, "deletePermanently").unwrap().disabled,
        false,
    );
    check(
        "and a local file keeps Move to Trash",
        entry(&listing_entries(&state()), "trash").is_some(),
        true,
    );
    let many = listing_entries(&st(|p| { p.hidden.clear(); p.selection_count = 2 }));
    let empty = listing_entries(&st(|p| { p.hidden.clear(); p.selection_count = 0 }));
    check("Open With stays disabled on multi-selection without shared apps", entry(&many, "openWith").unwrap().disabled, true);
    check("Properties stays enabled on valid multi-selection", entry(&many, "properties").unwrap().disabled, false);
    check("Properties stays disabled on empty selection", entry(&empty, "properties").unwrap().disabled, true);
    check(
        "Duplicate, which acts on one item, is hidden instead of dimmed",
        entry(&many, "duplicate").is_none(),
        true,
    );
    check(
        "multi-selection keeps Rename enabled for the bulk card",
        entry(&many, "rename").unwrap().disabled,
        false,
    );
    let rename = |count| {
        label(
            &i18n,
            entry(
                &listing_entries(&st(|p| {
                    p.hidden.clear();
                    p.selection_count = count
                })),
                "rename",
            ),
        )
    };
    check(
        "the file menu signals that Rename takes input for one row",
        rename(1),
        "Rename".into(),
    );
    check(
        "and Rename 2 items for two",
        rename(2),
        "Rename 2 Items".into(),
    );
    check(
        "and Rename 12 items for twelve",
        rename(12),
        "Rename 12 Items".into(),
    );
    check(
        "multi-selection keeps Permissions enabled on files",
        entry(
            &listing_entries(&st(|p| {
                p.hidden.clear();
                p.selection_count = 2;
                p.selection_modes = vec![0o100644, 0o100644]
            })),
            "permissions",
        )
        .unwrap()
        .disabled,
        false,
    );
    let copy = entry(&all, "copyAs").unwrap().submenu.clone().unwrap();
    check(
        "Copy as holds Path, Relative Path, Name, Stem, Folder path, URI and Shell-quoted",
        copy.iter()
            .map(|r| r.id.to_string())
            .collect::<Vec<_>>()
            .join(","),
        "copyPath,copyRelative,copyName,copyStem,copydirpath,copyUri,copyQuoted".into(),
    );
    check(
        "and each leaf wears the board's mark",
        copy.iter()
            .map(|r| r.glyph.unwrap())
            .collect::<Vec<_>>()
            .join(","),
        "file-text,corner-down-right,type,type,folder,globe,terminal".into(),
    );
    check(
        "Copy As rows read Path, Relative Path, Name, Name Without Extension, Folder Path, File URI, Shell-Quoted",
        labels(&i18n, &copy),
        "Path|Relative Path|Name|Name Without Extension|Folder Path|File URI|Shell-Quoted".into(),
    );
    let paste = entry(&all, "pasteAs").unwrap().submenu.clone().unwrap();
    check(
        "Paste as holds Link, Absolute link and Hard link",
        paste
            .iter()
            .map(|r| r.id.to_string())
            .collect::<Vec<_>>()
            .join(","),
        "pasteLink,pasteAbsoluteLink,pasteHardLink".into(),
    );
    check(
        "and Link shares Paste's mark rather than repeating it",
        paste
            .iter()
            .map(|r| r.glyph.unwrap())
            .collect::<Vec<_>>()
            .join(","),
        "symlink,symlink,copy".into(),
    );
    check(
        "Paste As rows read Link, Absolute Link, Hard Link",
        labels(&i18n, &paste),
        "Link|Absolute Link|Hard Link".into(),
    );
    check(
        "a linkless filesystem offers no Paste as rows at all",
        entry(
            &listing_entries(&st(|p| {
                p.hidden.clear();
                p.clipboard_available = true;
                p.can_link = false
            })),
            "pasteAs",
        )
        .is_none(),
        true,
    );
    check(
        "an empty clipboard's Paste As is hidden instead of dimmed",
        entry(&listing_entries(&st(|p| p.hidden.clear())), "pasteAs").is_none(),
        true,
    );
    let ro_bg = listing_entries(&st(|p| {
        p.has_row = false;
        p.hidden.clear();
        p.clipboard_available = true;
        p.dir_writable = false
    }));
    check(
        "a read-only folder turns its background write rows off",
        ["newFolder", "newFile", "paste"]
            .iter()
            .map(|a| entry(&ro_bg, a).unwrap().disabled)
            .collect::<Vec<_>>(),
        vec![true; 3],
    );
    for (listed, nested) in [(true, None), (false, None), (true, Some(false))] {
        let text = listing_entries(&st(|p| {
            p.has_row = false;
            p.hidden.clear();
            p.clipboard_text_available = true;
            (p.dir_writable, p.paste_writable) = (listed, nested)
        }));
        check(
            "copied text enables Paste, which only opens its path, and never Paste As",
            (
                entry(&text, "paste").unwrap().disabled,
                entry(&text, "pasteAs").is_none(),
            ),
            (false, true),
        );
    }
    let paste_in = |listed, nested| {
        let rows = listing_entries(&st(|p| {
            p.hidden.clear();
            p.clipboard_available = true;
            p.dir_writable = listed;
            p.paste_writable = Some(nested)
        }));
        ["paste", "pasteAs", "rename"].map(|a| entry(&rows, a).unwrap().disabled)
    };
    check(
        "Paste follows the open folder it lands in, and the other writes the listed one",
        (paste_in(false, true), paste_in(true, false)),
        ([false, false, true], [true, true, false]),
    );
    let ro = listing_entries(&st(|p| {
        p.hidden.clear();
        p.dir_writable = false
    }));
    check(
        "and its row write rows too",
        ["duplicate", "rename", "trash"]
            .iter()
            .map(|a| entry(&ro, a).unwrap().disabled)
            .collect::<Vec<_>>(),
        vec![true; 3],
    );
    let rw = listing_entries(&st(|p| p.hidden.clear()));
    check(
        "while a writable folder leaves them enabled",
        ["duplicate", "trash"]
            .iter()
            .map(|a| entry(&rw, a).unwrap().disabled)
            .collect::<Vec<_>>(),
        vec![false; 2],
    );
    check(
        "Show original is absent except on a symlink",
        entry(&rw, "showOriginal").is_none(),
        true,
    );
    check(
        "and present on one",
        entry(
            &listing_entries(&st(|p| {
                p.hidden.clear();
                p.row_is_symlink = true
            })),
            "showOriginal",
        )
        .is_some(),
        true,
    );
    check(
        "and present once something is",
        entry(
            &listing_entries(&st(|p| {
                p.has_row = false;
                p.hidden.clear()
            })),
            "invertSelection",
        )
        .is_some(),
        true,
    );
    check(
        "Invert selection remains present with nothing selected",
        entry(
            &listing_entries(&st(|p| {
                p.has_row = false;
                p.selection_count = 0;
                p.hidden.clear()
            })),
            "invertSelection",
        )
        .is_some(),
        true,
    );
    check(
        "the background shows Open in terminal while it stays hidden",
        entry(&listing_entries(&st(|p| p.has_row = false)), "openTerminal").is_some(),
        true,
    );
    check(
        "and the file menu hides it behind that same switch",
        entry(&listing_entries(&state()), "openTerminal").is_none(),
        true,
    );
    check(
        "with the switch off the file menu shows it too",
        entry(
            &listing_entries(&st(|p| p.hidden = strings(&["delete"]))),
            "openTerminal",
        )
        .is_some(),
        true,
    );
    check(
        "Open cannot be hidden",
        is_hidden(&strings(&["open"]), "open"),
        false,
    );
    let view = strings(&["toggleHidden", "toggleLangMarks", "openTerminal"]);
    check(
        "Settings > Menus takes the view rows off the file menu",
        actions(&listing_entries(&st(|p| p.hidden = view.clone()))).contains("toggle"),
        false,
    );
    check(
        "and the background keeps them with Open in Terminal",
        actions(&listing_entries(&st(|p| {
            p.hidden = view.clone();
            p.has_row = false;
        }))),
        "newFolder,newFile,paste,selectAll,invertSelection,openTerminal,addFavourite,sort,toggleHidden,toggleLangMarks,settings".into(),
    );
    check(
        "stored lower-case id hides corresponding action",
        entry(
            &listing_entries(&st(|p| p.hidden = strings(&["openwith"]))),
            "openWith",
        )
        .is_none(),
        true,
    );
    check(
        "hidden capability rows leave no doubled separators",
        separated(&listing_entries(&st(|p| {
            p.hidden = strings(&["compress", "convert", "taildrop", "dropbox"])
        }))),
        true,
    );
    let source =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/uischema.rs")).unwrap();
    let quoted: Vec<String> = SHIPPED_HIDDEN
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect();
    check(
        "the shipped hidden set is the one src/uischema.rs writes",
        quoted.iter().all(|q| source.contains(q.as_str())),
        true,
    );
    check(
        "with nothing stored the shipped set hides, and Add to Shelf waits for the shelf's switch",
        (
            effective_hidden(None, false).len(),
            effective_hidden(None, false).contains(&"shelf".to_owned()),
        ),
        (SHIPPED_HIDDEN.len() + 1, true),
    );
    check(
        "a stored shelf id never outranks the shelf's own switch",
        effective_hidden(Some(&strings(&["shelf"])), true),
        Vec::<String>::new(),
    );
}
