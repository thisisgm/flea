use super::*;
use flea::ui_logic_context_menus::Text;
use std::sync::Arc;

#[test]
fn plugin_mark_lead_ranks_after_brand_and_icon_before_glyph() {
    let mut row =
        Entry::leaf("plugin-send:example.send", Text::Data("Send".into())).with_glyph("network");
    assert_eq!(lead(&row), Lead::Cut("network"));

    let own = PluginMark {
        path: "/plugins/example.send/mark.svg".into(),
        svg: Arc::from(&b"<svg/>"[..]),
        fingerprint: 1,
    };
    row.mark = Some(own.clone());
    assert_eq!(lead(&row), Lead::Plugin(own));
    row.icon = Some("app-window".into());
    assert_eq!(lead(&row), Lead::Icon("app-window".into()));
    row.brand = Some(Brand::LocalSend);
    assert_eq!(lead(&row), Lead::Brand(Brand::LocalSend));
}
