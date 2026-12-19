use super::{build::Context, Brand, Entry, Text};
use crate::ui_logic_send_share::share::flux_status_key;

pub(super) fn assign(entry: &mut Entry, context: &Context) {
    entry.brand = Some(Brand::Flux);
    entry.glyph = None;
    let mut leaves: Vec<_> = context
        .flux_peers
        .iter()
        .map(|peer| {
            let label = peer.display_label();
            let name = if label.is_empty() {
                Text::Key("send.providers.unknown_peer")
            } else {
                Text::Data(label.into_owned())
            };
            let mut leaf =
                Entry::leaf(peer.id.clone(), name).with_glyph(if peer.device_type == "phone" {
                    "smartphone"
                } else {
                    "server"
                });
            leaf.label_prefix_len = peer.discriminator.as_ref().map(|code| code.len() + 2);
            if !peer.online {
                leaf.hint = Some(Text::Key("send.providers.flux_offline"));
            }
            leaf
        })
        .collect();
    if leaves.is_empty() {
        let key = if context.flux_refreshing {
            "send.providers.flux_checking"
        } else {
            flux_status_key(&context.flux_code)
        };
        let mut leaf = Entry::leaf("", Text::Key(key));
        leaf.disabled = true;
        leaf.busy = context.flux_refreshing;
        leaves.push(leaf);
    }
    entry.submenu = Some(leaves);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flux_flyout_keeps_daemon_status_visible_without_an_actionable_peer() {
        for (code, key) in [
            ("off", "send.providers.flux_off"),
            ("stopped", "send.providers.flux_stopped"),
            ("noPeers", "send.providers.flux_no_peers"),
        ] {
            let context = Context {
                flux_code: code.into(),
                ..Context::default()
            };
            let mut row = Entry::default();
            assign(&mut row, &context);
            assert!(!row.disabled);
            assert_eq!(row.brand, Some(Brand::Flux));
            let leaves = row.submenu.unwrap();
            assert_eq!(leaves.len(), 1);
            assert!(leaves[0].disabled);
            assert_eq!(leaves[0].label, Some(Text::Key(key)));
        }
    }
}
