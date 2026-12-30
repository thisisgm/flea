use super::*;

#[gpui::test]
fn the_open_with_card_draws_each_applications_own_icon(cx: &mut TestAppContext) {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.superpowers/FIX-MENU-ROWS");
    std::fs::create_dir_all(&base).unwrap();
    let base = base.canonicalize().unwrap();
    let made = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(base.join("openwith-icons.XXXXXXXX"))
        .output()
        .unwrap();
    assert!(made.status.success());
    let root = std::path::PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
    assert!(root.is_absolute() && root.starts_with(&base));
    std::fs::write(root.join(".flea-test-sandbox"), "fixture\n").unwrap();
    let icons: Vec<String> = [9, 18]
        .iter()
        .map(|width| {
            let path = root.join(format!("app-{width}.svg"));
            std::fs::write(&path, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18"><rect width="{width}" height="18" fill="red"/></svg>"#)).unwrap();
            path.to_str().unwrap().to_owned()
        })
        .collect();
    let (shell, mut cx, id) = opened(cx);
    deliver(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"path":"/files/mystery.xyz","kind":"Data","mime":"application/x-mystery","applications":[],"installed":[{{"id":"a.desktop","label":"Aether","icon":"{}","default":false}},{{"id":"b.desktop","label":"btop++","icon":"{}","default":false}}]}}"#,
            icons[0], icons[1]
        ),
    );
    let mut painted = Vec::new();
    for _ in 0..12 {
        cx.run_until_parked();
        crate::g2::context_menus::app_icons::PAINTED
            .with(|held| *held.borrow_mut() = Some(Vec::new()));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        painted = crate::g2::context_menus::app_icons::PAINTED
            .with(|held| held.borrow_mut().take().unwrap_or_default());
        if icons.iter().all(|icon| painted.contains(icon)) {
            break;
        }
    }
    for icon in &icons {
        assert!(
            painted.contains(icon),
            "the card paints each application's icon, not an empty slot: {painted:?}"
        );
    }
    quit(&shell, &mut cx);
}
