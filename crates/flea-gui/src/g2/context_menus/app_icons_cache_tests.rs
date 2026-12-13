use super::*;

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

#[test]
fn atomicity_icon_completions_share_a_refresh() {
    let mut cache = AppIcons::default();
    for index in 0..40 {
        let key = (index.to_string(), 16);
        let (request, _) = cache.request(key.clone()).unwrap();
        assert_eq!(cache.complete(&key, request, icon()), index == 0);
    }
    cache.refresh_pending = false;
    let key = ("later".into(), 16);
    let (request, _) = cache.request(key.clone()).unwrap();
    assert!(cache.complete(&key, request, icon()));
}
