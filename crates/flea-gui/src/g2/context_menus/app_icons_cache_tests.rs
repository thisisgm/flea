use super::*;
use gpui::AppContext;

fn icon() -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(1, 1),
    )]))
}

#[test]
fn atomicity_icon_cache_evicts_the_least_recently_used_slot() {
    let mut cache = AppIcons::default();
    let key = |index: usize| (index.to_string(), 16);
    for index in 0..MAX_HELD_ICONS {
        let (request, evicted) = cache.request(key(index)).unwrap();
        assert!(evicted.is_none());
        cache.complete(&key(index), request, icon());
    }
    assert!(cache.request(key(0)).is_none());
    let oldest = Arc::downgrade(cache.held[&key(1)].image.as_ref().unwrap());
    let stale = cache.held[&key(1)].request;
    let (_, evicted) = cache.request(key(MAX_HELD_ICONS)).unwrap();
    assert_eq!(cache.held.len(), MAX_HELD_ICONS);
    assert!(cache.held.contains_key(&key(0)));
    assert!(!cache.held.contains_key(&key(1)));
    let evicted = evicted.unwrap();
    assert!(std::ptr::eq(Arc::as_ptr(&evicted), oldest.as_ptr()));
    assert_eq!(Arc::strong_count(&evicted), 1);
    cache.request(key(1)).unwrap();
    assert!(!cache.complete(&key(1), stale, icon()));
    assert!(cache.held[&key(1)].image.is_none());
}

#[gpui::test]
fn atomicity_icon_completions_share_a_window_frame(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, _| AtlasHost(Vec::new()));
    let entity = window.update(cx, |_, _, cx| cx.entity()).unwrap();
    let owner = entity.entity_id();
    let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = notifications.clone();
    let _subscription = cx.update(|cx| cx.observe(&entity, move |_, _| seen.set(seen.get() + 1)));
    cx.update(|cx| {
        for _ in 0..40 {
            notify_icons(cx, window.into(), owner);
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 1);
        assert_eq!(window.simulate_next_frame(cx), 0);
    })
    .unwrap();
    assert_eq!(notifications.get(), 1);
    cx.update(|cx| notify_icons(cx, window.into(), owner));
    assert!(cx.update(|cx| cx.global::<AppIcons>().pending.contains_key(&window.into())));
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    assert!(cx.update(|cx| cx.global::<AppIcons>().pending.is_empty()));
    assert_eq!(notifications.get(), 1);
}

struct AtlasHost(Vec<String>);

impl gpui::Render for AtlasHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        use gpui::{div, prelude::*};
        let ink = crate::palette::Theme::default().foreground;
        div()
            .size_full()
            .flex()
            .flex_wrap()
            .children(self.0.iter().map(|name| mark(name.clone(), 16., ink)))
    }
}

#[gpui::test]
fn atomicity_icon_eviction_releases_the_active_window_atlas(cx: &mut gpui::TestAppContext) {
    let names: Vec<_> = (0..MAX_HELD_ICONS).map(|index| index.to_string()).collect();
    let handle = cx.add_window(|window, cx| {
        let side = pixels(16., window);
        let cache = cx.default_global::<AppIcons>();
        for name in &names {
            let key = (name.clone(), side);
            let (request, _) = cache.request(key.clone()).unwrap();
            cache.complete(&key, request, icon());
        }
        AtlasHost(names.clone())
    });
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/vf-more-app-icon.png")
        .to_str()
        .unwrap()
        .to_owned();
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    let evicted = handle
        .update(cx, |host, window, cx| {
            let cache = cx.default_global::<AppIcons>();
            let side = pixels(16., window);
            for name in &names {
                let image = cache.held[&(name.clone(), side)].image.as_ref().unwrap();
                assert!(window.has_image_atlas_entry(image));
            }
            let oldest = cache.held[&(names[0].clone(), side)]
                .image
                .as_ref()
                .unwrap();
            assert_eq!(Arc::strong_count(oldest), 1);
            let mut probe = Arc::try_unwrap(icon()).unwrap();
            probe.id = oldest.id;
            load([path.clone()], 16., window, cx);
            host.0[0] = path.clone();
            cx.notify();
            probe
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let new_icon = held_at(&path, 16., window, cx).unwrap();
        assert!(window.has_image_atlas_entry(&new_icon));
        assert!(!window.has_image_atlas_entry(&evicted));
    })
    .unwrap();
}
