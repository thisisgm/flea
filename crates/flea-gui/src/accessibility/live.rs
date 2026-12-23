//! Shared live-region announcements and dialog descriptions for assistive technology.
use super::button::{live_node, Inert};
use gpui::{prelude::*, Div, Role, SharedString, Stateful};

/// Join non-empty trimmed segments into one spoken description.
pub(crate) fn join_parts<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Apply Dialog role, title and optional body description through one shared helper.
pub(crate) fn dialog(
    card: Stateful<Div>,
    title: impl Into<SharedString>,
    description: impl AsRef<str>,
) -> Stateful<Div> {
    let description = description.as_ref().trim();
    card.role(Role::Dialog)
        .aria_label(title)
        .when(!description.is_empty(), |card| {
            card.aria_description(description.to_owned())
        })
}

/// Expose one live-region status or alert node without disturbing visual layout.
pub(crate) fn announcement(
    id: &'static str,
    text: impl Into<SharedString>,
    assertive: bool,
) -> Inert {
    live_node(id, text.into(), assertive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        accesskit::{Live, Node},
        div, Element,
    };

    #[test]
    fn live_region_announces_polite_receipts_and_assertive_errors() {
        let empty = announcement("live", "   ", false);
        assert_eq!(empty.a11y_role(), None);
        assert!(empty.id().is_none());

        let polite = announcement("live", "Copied 1 item", false);
        let mut node = Node::new(polite.a11y_role().unwrap());
        polite.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Status);
        assert_eq!(node.live(), Some(Live::Polite));
        assert!(node.is_live_atomic());
        assert_eq!(node.label(), Some("Copied 1 item"));

        let assertive = announcement("live", "Permission denied", true);
        let mut node = Node::new(assertive.a11y_role().unwrap());
        assertive.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Alert);
        assert_eq!(node.live(), Some(Live::Assertive));
        assert!(node.is_live_atomic());
        assert_eq!(node.label(), Some("Permission denied"));
    }

    #[test]
    fn dialog_helper_sets_title_and_nonempty_body_description() {
        let card = dialog(
            div().id("delete"),
            "Delete 2 items permanently?",
            "2 items (14 kB). This cannot be undone.",
        );
        let mut node = Node::new(card.a11y_role().unwrap());
        card.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Dialog);
        assert_eq!(node.label(), Some("Delete 2 items permanently?"));
        assert_eq!(
            node.description(),
            Some("2 items (14 kB). This cannot be undone.")
        );

        let bare = dialog(div().id("bare"), "Title", "   ");
        let mut node = Node::new(bare.a11y_role().unwrap());
        bare.write_a11y_info(&mut node);
        assert_eq!(node.description(), None);
    }
}
