//! What a held drag says over its target: the row's caption and the status line.
use super::*;
use flea::ui_logic_drag_drop::{drop_label, line_to, PasteAsk, Verb};

/// None while a folder's disk facts are unread, or when a release there would do nothing.
pub(super) fn said(
    catalog: &flea::i18n::I18n,
    aim: &Aim,
    lift: &Lift,
    modifiers: gpui::Modifiers,
) -> Option<(String, String)> {
    match &aim.place {
        Place::Trash => Some((
            drop_label(catalog, Verb::Move),
            dropping::line(
                catalog,
                Some(&dropping::Request::Paths(
                    lift.paths.clone().unwrap_or_default(),
                )),
                "",
            ),
        )),
        Place::Taildrop(_) => Some((
            catalog.tr("tailnet.drop.here"),
            catalog.tr_args("tailnet.drop.line", &[&aim.name]),
        )),
        Place::Folder(dest) => aim.facts.and_then(|facts| {
            let held = Dropping::own(lift, modifiers.control, modifiers.shift);
            let verb = match decide(&held, dest, facts) {
                Landing::Ask(PasteAsk::Link { .. }) => Verb::Link,
                Landing::Ask(PasteAsk::Transfer { op, .. }) if op == "move" => Verb::Move,
                Landing::Ask(PasteAsk::Transfer { .. }) => Verb::Copy,
                _ => return None,
            };
            Some((
                drop_label(catalog, verb),
                line_to(catalog, lift.rows.len(), &aim.name, verb),
            ))
        }),
    }
}
