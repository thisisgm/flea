use super::*;

#[test]
fn a_refused_write_names_itself_in_the_footer() {
    let mut store = MemoryStore::new(parse("{}").unwrap());
    store.refuse = true;
    let mut panel = Panel::new(Box::new(store), Facts::default(), english());
    while label(&panel) != "Show Git status" {
        press(&mut panel, &["j"]);
    }
    press(&mut panel, &["l"]);
    assert!(
        panel
            .rows
            .iter()
            .any(|row| row.footer && row.label.resolve(&panel.catalog) == "Saved"),
        "l never toggles a check"
    );
    press(&mut panel, &["space"]);
    let footer = panel.rows.iter().find(|row| row.footer).expect("footer");
    assert_eq!(
        footer.label.resolve(&panel.catalog),
        "That setting could not be saved."
    );
    assert_eq!(panel.document().get("showGitStatus"), None);
}
