//! Absolute overlay ground shared by peek heroes.
use crate::{columns::TrackState, state::Shell, window::columns::Columns};
use gpui::{div, prelude::*, AppContext, Context};
use std::rc::Rc;
/// A peek track's tile fills the track from its corner: an in-flow child would stand below the 100 percent tall Element.
pub(super) fn tile() -> gpui::Div {
    gpui::div().absolute().top_0().left_0().size_full()
}

/// The loading mark over its line, centred in the track it fills: a peek's tile, or the active track once its listing fell back.
pub(super) fn loading_tile(
    mark: Rc<crate::feedback::spinner::Crawl>,
    typeface: &crate::list::Typeface,
    ink: gpui::Hsla,
    line: gpui::SharedString,
    window: &gpui::Window,
) -> gpui::Div {
    tile()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(crate::feedback::spinner::hero(
            mark,
            div()
                .text_size(typeface.caption)
                .font_family(typeface.font.family.clone())
                .text_color(ink)
                .child(line),
            typeface,
            window,
        ))
}

pub(super) fn sync_tile(
    columns: &mut Columns,
    view: &crate::columns::TrackView,
    revision: u64,
    catalog: &flea::i18n::I18n,
    cx: &mut Context<Shell>,
) {
    let at = view.slot.index();
    let key = (view.path.clone(), view.state, revision);
    if columns.shown[at].as_ref() == Some(&key) {
        return;
    }
    if let Some(hero) = &columns.heroes[at] {
        hero.update(cx, |hero, cx| hero.hide(cx));
    }
    if view.state == TrackState::Empty {
        let hero = columns.heroes[at].get_or_insert_with(|| {
            cx.new(|cx| {
                let mut hero = crate::g2::status_feedback::hero::EmptyHero::new(catalog, cx);
                hero.set_overlaid();
                hero
            })
        });
        hero.update(cx, |hero, cx| {
            hero.translated(catalog);
            hero.show(columns.area.hero_settled.as_deref() != Some(&view.path), cx);
        });
    } else if let TrackState::Locked(mode) = view.state {
        let notice = columns.notices[at].get_or_insert_with(|| {
            cx.new(|_| crate::g2::status_feedback::state::StateMessage::new())
        });
        notice.update(cx, |notice, cx| {
            notice.set(
                Some(crate::g2::status_feedback::state::Facts::failed(
                    "scan",
                    "Permission denied",
                    mode,
                    catalog,
                )),
                cx,
            )
        });
    }
    columns.shown[at] = Some(key);
}
