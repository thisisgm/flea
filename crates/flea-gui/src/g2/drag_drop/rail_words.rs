//! What a held drag says over its target: the row's caption and the status line.
use super::*;
use flea::ui_logic_drag_drop::{drop_label, line_to, PasteAsk, Verb};

/// The resolved Copy/Move/Link verb for a rail, row, or tab aim, or None when unread, refused, or non-transfer.
pub(super) fn verb(aim: &Aim, lift: &Lift, modifiers: gpui::Modifiers) -> Option<Verb> {
    match &aim.place {
        Place::Trash => Some(Verb::Move),
        Place::Taildrop(_) => None,
        Place::Folder(dest) => aim.facts.and_then(|facts| {
            let held = Dropping::own(lift, modifiers.control, modifiers.shift);
            match decide(&held, dest, facts) {
                Landing::Ask(PasteAsk::Link { .. }) => Some(Verb::Link),
                Landing::Ask(PasteAsk::Transfer { op, .. }) if op == "move" => Some(Verb::Move),
                Landing::Ask(PasteAsk::Transfer { .. }) => Some(Verb::Copy),
                _ => None,
            }
        }),
    }
}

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
        Place::Folder(_) => verb(aim, lift, modifiers).map(|verb| {
            (
                drop_label(catalog, verb),
                line_to(catalog, lift.rows.len(), &aim.name, verb),
            )
        }),
    }
}
