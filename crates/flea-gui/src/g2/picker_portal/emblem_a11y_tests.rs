//! Regression tests for localized status emblem AccessKit descriptions in Picker List and Grid views.
use super::process::Line;
use super::tests::fixture::{Fake, Root};
use super::{Children, Picker};
use crate::window::locale::Snapshot;
use flea::ui_logic_picker_portal as logic;
use flea::ui_logic_plugin_settings::emblems::Emblem;
use gpui::{accesskit::Role as AkRole, px, size, TestAppContext, VisualTestContext};
use std::sync::Arc;

fn build_picker(
    cx: &mut TestAppContext,
    locale: Snapshot,
) -> (gpui::Entity<Picker>, VisualTestContext, Fake, Root) {
    let (checks, listing) = (Fake::new(), Fake::new());
    let root = Root::new();
    let reply = root.reply();
    let req = logic::request("{}");
    let children = Children {
        checks: Box::new(checks),
        listing: Box::new(listing.clone()),
    };
    let (picker, mut visual) =
        cx.add_window_view(|_, cx| Picker::new(req, reply, "/home/test", locale, children, cx));
    visual.simulate_resize(size(px(900.), px(640.)));
    visual.simulate_accessibility_activation();
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    (picker, visual, listing, root)
}

fn feed_emblem_rows(picker: &gpui::Entity<Picker>, visual: &mut VisualTestContext, listing: &Fake) {
    let generation = picker.read_with(visual, |p, cx| p.browse.listing.read(cx).generation());
    listing.say(Line::Reply(format!(
        r#"{{"t":"listed","path":"/home/test","n":3,"pickerGen":{generation}}}"#
    )));
    listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"listing":1,"pickerGen":{generation},"rows":[{{"n":"pair.txt","d":false,"s":10,"m":0,"p":33188,"i":"text-plain","t":false,"k":0,"em":["syncing","shared"]}},{{"n":"second_only.txt","d":false,"s":10,"m":0,"p":33188,"i":"text-plain","t":false,"k":0,"em":["shared"]}},{{"n":"plain.txt","d":false,"s":10,"m":0,"p":33188,"i":"text-plain","t":false,"k":0}}]}}"#
    )));
    visual.run_until_parked();
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });

    // Exercise an explicit missing-first-mark slot [None, Some(Shared)] on row 1.
    picker.update(visual, |p, cx| {
        p.browse.listing.update(cx, |v, cx| {
            v.listing_mut()
                .set_test_emblems(1, [None, Some(Emblem::Shared)]);
            cx.notify();
        });
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });

    // Verify exact emblem slot shapes, including missing first mark [None, Some(Shared)].
    picker.read_with(visual, |p, cx| {
        let held = p.browse.listing.read(cx).listing().held();
        assert_eq!(
            held.row(0).expect("pair.txt").emblems,
            [Some(Emblem::Syncing), Some(Emblem::Shared)]
        );
        assert_eq!(
            held.row(1).expect("second_only.txt").emblems,
            [None, Some(Emblem::Shared)]
        );
        assert_eq!(held.row(2).expect("plain.txt").emblems, [None, None]);
    });
}

fn a11y_descriptions(
    visual: &mut VisualTestContext,
) -> (Option<String>, Option<String>, Option<String>) {
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let update = window.last_a11y_update().expect("picker a11y update");
        let find = |name: &str| {
            update
                .tree
                .nodes
                .iter()
                .find(|(_, node)| node.role() == AkRole::ListItem && node.label() == Some(name))
                .unwrap_or_else(|| panic!("missing picker ListItem {name:?}"))
                .1
                .description()
                .map(str::to_owned)
        };
        (find("pair.txt"), find("second_only.txt"), find("plain.txt"))
    })
}

#[gpui::test]
fn picker_list_and_grid_expose_german_emblem_descriptions_on_init_and_locale_change(
    cx: &mut TestAppContext,
) {
    let de = Snapshot {
        revision: 1,
        catalog: crate::row::fit_tests::catalog("de"),
    };
    let (picker, mut visual, listing, _root) = build_picker(cx, de);
    feed_emblem_rows(&picker, &mut visual, &listing);

    // German List mode.
    assert_eq!(
        a11y_descriptions(&mut visual),
        (
            Some("Synchronisiert gerade, Geteilt".into()),
            Some("Geteilt".into()),
            None,
        ),
        "picker List mode must expose German emblem descriptions"
    );

    // Switch to German Grid mode.
    picker.update(&mut visual, |p, cx| {
        p.browse.listing.update(cx, |v, cx| {
            v.set_view("grid");
            cx.notify();
        });
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    assert_eq!(
        a11y_descriptions(&mut visual),
        (
            Some("Synchronisiert gerade, Geteilt".into()),
            Some("Geteilt".into()),
            None,
        ),
        "picker Grid mode must expose German emblem descriptions"
    );

    // Runtime locale change: start in English, switch to German, verify both Grid and List update.
    let en = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (picker2, mut visual2, listing2, _root2) = build_picker(cx, en);
    feed_emblem_rows(&picker2, &mut visual2, &listing2);
    picker2.update(&mut visual2, |p, cx| {
        p.browse.listing.update(cx, |v, cx| {
            v.set_view("grid");
            cx.notify();
        });
        cx.notify();
    });
    visual2.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    assert_eq!(
        a11y_descriptions(&mut visual2),
        (Some("Syncing, Shared".into()), Some("Shared".into()), None),
        "initial English picker Grid"
    );

    let de2 = Snapshot {
        revision: 2,
        catalog: crate::row::fit_tests::catalog("de"),
    };
    picker2.update(&mut visual2, |p, cx| p.set_locale(de2, cx));
    assert_eq!(
        a11y_descriptions(&mut visual2),
        (
            Some("Synchronisiert gerade, Geteilt".into()),
            Some("Geteilt".into()),
            None,
        ),
        "picker Grid must update emblem descriptions on set_locale"
    );
    picker2.update(&mut visual2, |p, cx| {
        p.browse.listing.update(cx, |v, cx| {
            v.set_view("list");
            cx.notify();
        });
        cx.notify();
    });
    assert_eq!(
        a11y_descriptions(&mut visual2),
        (
            Some("Synchronisiert gerade, Geteilt".into()),
            Some("Geteilt".into()),
            None,
        ),
        "picker List must update emblem descriptions on set_locale"
    );
}
