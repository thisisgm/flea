//! About names the default file manager as its own desktop entry does.
use super::{entry_name, handler_name, handler_name_from};
use crate::backend::testdir::TestDir;

#[test]
fn a_desktop_id_reads_as_its_entrys_own_name() {
    let data = TestDir::new("about-handler");
    data.dir("applications");
    data.dir("applications/org");
    data.dir("applications/kde-org");
    data.file(
        "applications/folio.desktop",
        "[Desktop Entry]\nType=Application\nName[de]=Mappe\nName=Folio\nExec=folio %U\n",
    );
    data.file(
        "applications/com.thisisgm.flea.desktop",
        "# Flea\n[Desktop Entry]\nGenericName=File Manager\nName = Flea\n[Desktop Action new]\nName=New Window\n",
    );
    data.file(
        "applications/org/files.desktop",
        "[Desktop Entry]\nName=Nested\\sFiles\n",
    );
    data.file(
        "applications/kde-org/files.desktop",
        "[Desktop Entry]\nName=Mixed Dash Files\n",
    );
    data.file("applications/nameless.desktop", "[Desktop Entry]\nExec=x\n");
    let name = |id: &str| {
        handler_name_from(id, |relative| {
            Some(data.join(relative)).filter(|path| path.is_file())
        })
    };
    assert_eq!(name("folio.desktop"), "Folio");
    assert_eq!(name("com.thisisgm.flea.desktop"), "Flea");
    assert_eq!(name("org-files.desktop"), "Nested Files");
    assert_eq!(name("kde-org-files.desktop"), "Mixed Dash Files");
    for raw in [
        "nameless.desktop",
        "absent.desktop",
        "../applications/folio.desktop",
        "..-folio.desktop",
        "",
    ] {
        assert_eq!(name(raw), raw);
    }
    assert_eq!(
        handler_name("flea-no-such-entry.desktop"),
        "flea-no-such-entry.desktop"
    );
}

#[test]
fn only_the_desktop_entry_group_can_name_it() {
    assert_eq!(entry_name("Name=Loose\n"), None);
    assert_eq!(
        entry_name("[Desktop Entry]\n[Desktop Action new]\nName=New Window\n"),
        None
    );
}
