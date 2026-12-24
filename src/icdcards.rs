// The one read of /sys/class/drm a launch makes: the cards, and which of them light a display.
use crate::vulkan::{is_card, is_render_node};
use std::path::Path;

pub(crate) struct Cards {
    // Every card and render node, such as card1 or renderD128.
    pub nodes: Vec<String>,
    // One entry per connected connector: the card it is on.
    pub lit: Vec<String>,
}

// None when the directory cannot be read whole, so no rule decides on part of it.
// Sample input: card1, renderD128, and card1-eDP-1 whose status reads "connected".
pub(crate) fn read(drm: &Path) -> Option<Cards> {
    let mut cards = Cards {
        nodes: Vec::new(),
        lit: Vec::new(),
    };
    for entry in std::fs::read_dir(drm).ok()? {
        let name = entry.ok()?.file_name();
        let name = name.to_string_lossy();
        if is_card(&name) || is_render_node(&name) {
            cards.nodes.push(name.into_owned());
            continue;
        }
        let Some((card, _)) = name.split_once('-') else {
            continue;
        };
        if !is_card(card) {
            continue;
        }
        let status = std::fs::read_to_string(drm.join(&*name).join("status")).unwrap_or_default();
        if status.trim() == "connected" {
            cards.lit.push(card.to_string());
        }
    }
    cards.nodes.sort();
    cards.lit.sort();
    Some(cards)
}
