//! Slot-sized off-thread List/Columns decode, List->Grid/HiDPI upgrades, and Grid->List eviction.
use super::{
    decode::{decode_png, fit_edge},
    retain_tests::tile_px,
    Pictures, Slot, LIST_CAP,
};
use crate::{backend::Backend, grid::join_tests::named_shell, state::Shell, window::startup::View};
use flea::protocol::RowFacts;
use gpui::{px, size, TestAppContext, WindowHandle};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

const LOCAL: &str = r#"{"t":"fsinfo","path":"/files","class":""}"#;

pub(super) struct Sandbox(pub(super) PathBuf);

impl Sandbox {
    pub(super) fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("flea-slot-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".flea-test-sandbox"), "").unwrap();
        Self(dir)
    }

    fn write_rgba(&self, name: &str, w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> String {
        let path = self.0.join(name);
        image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(f(x, y)))
            .save(&path)
            .unwrap();
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

pub(super) fn open(
    cx: &mut TestAppContext,
    view: View,
) -> (WindowHandle<Shell>, impl FnMut() -> Option<String> + use<>) {
    let (backend, lines) = Backend::test_lines();
    let handle = cx.open_window(size(px(1200.), px(700.)), |window, cx| {
        let mut shell = named_shell(backend, cx);
        let host = shell.panes[0].as_mut().unwrap();
        for (at, row) in Rc::get_mut(&mut host.pane.held)
            .unwrap()
            .rows
            .iter_mut()
            .enumerate()
        {
            *row = RowFacts {
                name: format!("photo-{at:03}.png"),
                icon: "image-x-generic".into(),
                mode: 0o100644,
                size: 1000 + at as u64,
                mtime: 1_700_000_000,
                ..Default::default()
            };
        }
        host.changed(&shell.locale);
        shell.set_view(view, window, cx);
        shell
    });
    (handle, lines)
}

pub(super) fn step(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    crate::grid::join_tests::presented_frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| shell.sync_grid_pictures(window, cx))
        .unwrap();
    crate::grid::join_tests::presented_frame(cx, handle);
}

pub(super) fn deliver(cx: &mut TestAppContext, handle: WindowHandle<Shell>, line: &str) {
    let event = Backend::test_reply_line(line);
    handle
        .update(cx, |shell, window, cx| {
            shell.grid_pictures_event(0, &event, window, cx);
        })
        .unwrap();
}

pub(super) fn settle_local(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    lines: &mut impl FnMut() -> Option<String>,
) {
    step(cx, handle);
    while lines().is_some() {}
    deliver(cx, handle, LOCAL);
    step(cx, handle);
    cx.executor().advance_clock(Duration::from_millis(70));
    cx.run_until_parked();
    step(cx, handle);
    while lines().is_some() {}
}

pub(super) fn switch(cx: &mut TestAppContext, handle: WindowHandle<Shell>, view: View) {
    handle
        .update(cx, |shell, window, cx| shell.set_view(view, window, cx))
        .unwrap();
    step(cx, handle);
    cx.run_until_parked();
    step(cx, handle);
}

pub(super) fn slot_px(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> u32 {
    handle
        .update(cx, |shell, window, _| {
            let slot = shell.panes[0]
                .as_ref()
                .unwrap()
                .list
                .borrow()
                .file_metrics()
                .slot;
            (slot * window.scale_factor()).ceil() as u32
        })
        .unwrap()
}

pub(super) fn thumbed(row: usize, file: &str) -> String {
    format!(r#"{{"t":"thumbed","row":{row},"file":"{file}","ms":2}}"#)
}

pub(super) fn pictures(shell: &Shell) -> Rc<Pictures> {
    Rc::clone(&shell.panes[0].as_ref().unwrap().list.borrow().pictures)
}

#[test]
fn slot_decode_bounds_dimensions_preserves_aspect_alpha_and_never_upscales() {
    let dir = Sandbox::new("unit");
    let square = dir.write_rgba("sq.png", 256, 256, |x, y| [(x as u8), (y as u8), 180, 255]);
    let wide_alpha = dir.write_rgba("alpha.png", 256, 128, |_, _| [210, 40, 12, 160]);
    let tiny = dir.write_rgba("tiny.png", 16, 12, |_, _| [10, 20, 30, 255]);

    assert_eq!(fit_edge((256, 256), 24), (24, 24));
    assert_eq!(fit_edge((256, 128), 24), (24, 12));
    assert_eq!(fit_edge((16, 12), 24), (16, 12));

    let d1 = decode_png(Path::new(&square), Some(24)).unwrap();
    assert_eq!(
        (d1.image.size(0).width.0, d1.image.size(0).height.0),
        (24, 24)
    );
    assert_eq!(d1.capped, Some(24));
    assert!(256 * 256 * 4 / d1.image.as_bytes(0).unwrap().len() > 50);

    let d2 = decode_png(Path::new(&square), Some(48)).unwrap();
    assert_eq!(
        (d2.image.size(0).width.0, d2.image.size(0).height.0),
        (48, 48)
    );
    assert_eq!(d2.capped, Some(48));
    assert!(256 * 256 * 4 / d2.image.as_bytes(0).unwrap().len() > 25);

    let da = decode_png(Path::new(&wide_alpha), Some(24)).unwrap();
    assert_eq!(
        (da.image.size(0).width.0, da.image.size(0).height.0),
        (24, 12)
    );
    for px in da.image.as_bytes(0).unwrap().as_chunks::<4>().0 {
        assert!((i16::from(px[0]) - 12).abs() <= 2 && (i16::from(px[1]) - 40).abs() <= 2);
        assert!((i16::from(px[2]) - 210).abs() <= 2 && (i16::from(px[3]) - 160).abs() <= 2);
    }

    let dt = decode_png(Path::new(&tiny), Some(24)).unwrap();
    assert_eq!(
        (dt.image.size(0).width.0, dt.image.size(0).height.0),
        (16, 12)
    );
    assert_eq!(dt.capped, None);
}

#[gpui::test]
fn list_decodes_at_slot_size_and_list_to_grid_upgrades_cleanly(cx: &mut TestAppContext) {
    let dir = Sandbox::new("list-grid");
    let big = dir.write_rgba("big.png", 256, 256, |x, y| [x as u8, y as u8, 90, 255]);
    let tiny = dir.write_rgba("tiny.png", 16, 12, |_, _| [40, 80, 120, 255]);
    let (handle, mut lines) = open(cx, View::List);
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big));
    deliver(cx, handle, &thumbed(1, &tiny));
    cx.run_until_parked();
    step(cx, handle);

    let spx = slot_px(cx, handle);
    let (list_big, list_tiny, faded_len, list_pixels) = handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            let map = pics.map.borrow();
            let size_of = |row: usize| match map.slots.get(&row) {
                Some(Slot::Ready { picture, .. }) => Some(picture.decoded()),
                _ => None,
            };
            (
                size_of(0),
                size_of(1),
                map.faded.len(),
                map.retained_pixels(),
            )
        })
        .unwrap();
    assert_eq!(list_big, Some((spx, spx)));
    assert_eq!(list_tiny, Some((16, 12)));
    assert_eq!(faded_len, 0);
    assert!(list_pixels < 256 * 256 / 15);

    switch(cx, handle, View::Grid);
    let sent: Vec<String> = std::iter::from_fn(&mut lines).collect();
    assert!(sent.iter().all(|line| !line.contains("\"rows\":[0")));
    let (grid_big, grid_tiny, retired) = handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            let map = pics.map.borrow();
            let size_of = |row: usize| match map.slots.get(&row) {
                Some(Slot::Ready {
                    picture, capped, ..
                }) => Some((picture.decoded(), *capped)),
                _ => None,
            };
            (size_of(0), size_of(1), map.counters.retired)
        })
        .unwrap();
    let edge = tile_px(cx, handle);
    assert_eq!(grid_big, Some(((edge, edge), Some(edge))));
    assert_eq!(grid_tiny, Some(((16, 12), None)));
    assert!(retired >= 1);
}

#[gpui::test]
fn list_scale_change_upgrades_slot_thumbnails_for_hidpi(cx: &mut TestAppContext) {
    let dir = Sandbox::new("hidpi");
    let big = dir.write_rgba("big.png", 256, 256, |x, y| [x as u8, y as u8, 200, 255]);
    let (handle, mut lines) = open(cx, View::List);
    {
        let visual = gpui::VisualTestContext::from_window(handle.into(), cx);
        visual.simulate_scale_factor_change(1.);
    }
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big));
    cx.run_until_parked();
    step(cx, handle);

    let s1 = slot_px(cx, handle);
    let lend0 = |cx: &mut TestAppContext| {
        handle
            .update(cx, |shell, _, _| {
                let host = shell.panes[0].as_ref().unwrap();
                pictures(shell)
                    .lend(0, &host.pane.held.rows[0])
                    .map(|p| p.decoded())
            })
            .unwrap()
    };
    assert_eq!(lend0(cx), Some((s1, s1)));

    {
        let visual = gpui::VisualTestContext::from_window(handle.into(), cx);
        visual.simulate_scale_factor_change(2.);
    }
    step(cx, handle);
    cx.run_until_parked();
    step(cx, handle);
    let s2 = slot_px(cx, handle);
    assert!(s2 > s1);
    assert_eq!(lend0(cx), Some((s2, s2)));
}

#[gpui::test]
fn grid_to_list_retires_oversized_textures_and_rebounds_memory(cx: &mut TestAppContext) {
    let dir = Sandbox::new("grid-list");
    let big = dir.write_rgba("big.png", 256, 256, |x, y| [x as u8, 100, y as u8, 255]);
    let (handle, mut lines) = open(cx, View::Grid);
    settle_local(cx, handle, &mut lines);
    for row in 0..8 {
        deliver(cx, handle, &thumbed(row, &big));
    }
    cx.run_until_parked();
    step(cx, handle);

    let grid_pixels = handle
        .update(cx, |shell, _, _| pictures(shell).retained_pixels())
        .unwrap();
    let tile = u64::from(tile_px(cx, handle)).pow(2);
    assert_eq!(grid_pixels, 8 * tile);

    switch(cx, handle, View::List);
    let spx = slot_px(cx, handle);
    let (list_pixels, retired) = handle
        .update(cx, |shell, _, _| {
            let pics = pictures(shell);
            (pics.retained_pixels(), pics.counters().retired)
        })
        .unwrap();
    assert!(retired >= 8);
    assert!(list_pixels <= 8 * u64::from(spx) * u64::from(spx));
    assert!(list_pixels < grid_pixels);

    switch(cx, handle, View::Grid);
    let restored = handle
        .update(cx, |shell, _, _| pictures(shell).retained_pixels())
        .unwrap();
    assert_eq!(restored, 8 * tile);
}

#[test]
fn list_mode_tightens_slot_cap_and_immediately_retires_oversized_offscreen() {
    use crate::grid::element::{Identity, PictureKind, Thumbnail};
    let make = |name: &str, side: u32, capped: Option<u32>| Slot::Ready {
        file: String::new(),
        picture: std::sync::Arc::new(Thumbnail {
            identity: Identity {
                name: name.into(),
                size: 1,
                mtime: 1,
            },
            kind: PictureKind::Image,
            image: std::sync::Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::new(side, side),
            )])),
        }),
        image: true,
        capped,
        redecoding: None,
    };
    let mut map = super::Map {
        target: Some(24),
        list: true,
        ..Default::default()
    };
    for row in 0..LIST_CAP + 20 {
        map.remember(row, make(&format!("{row}.png"), 24, Some(24)));
    }
    assert_eq!(map.order.len(), LIST_CAP);
    assert_eq!(map.retained_pixels(), LIST_CAP as u64 * 24 * 24);

    let mut map = super::Map {
        drawn: Some(super::surface::Want {
            span: (0, 1),
            only: None,
        }),
        ..Default::default()
    };
    map.remember(0, make("drawn.png", 256, None));
    map.remember(50, make("offscreen-big.png", 256, None));
    map.remember(51, make("offscreen-small.png", 16, None));
    map.carried.push_back(make("carried-big.png", 256, None));
    map.carried.push_back(make("carried-small.png", 16, None));
    map.retire_oversized(24);
    assert!(map.slots.contains_key(&0));
    assert!(!map.slots.contains_key(&50));
    assert!(map.slots.contains_key(&51));
    assert_eq!(map.carried.len(), 1);
    assert_eq!(map.counters.retired, 2);
}

#[gpui::test]
fn failed_upgrade_forgets_capped_slot_and_reasks_backend(cx: &mut TestAppContext) {
    let dir = Sandbox::new("upgrade-fail");
    let big = dir.write_rgba("evicted.png", 256, 256, |x, y| [x as u8, y as u8, 60, 255]);
    let (handle, mut lines) = open(cx, View::List);
    settle_local(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(0, &big));
    cx.run_until_parked();
    step(cx, handle);
    std::fs::remove_file(&big).unwrap();
    switch(cx, handle, View::Grid);
    handle
        .update(cx, |shell, _, _| {
            let p = pictures(shell);
            let m = p.map.borrow();
            assert!(!m.slots.contains_key(&0) && !p.own_pixels(0) && m.counters.retired >= 1);
        })
        .unwrap();
    while lines().is_some() {}
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    step(cx, handle);
    let sent: Vec<String> = std::iter::from_fn(&mut lines).collect();
    assert!(sent
        .iter()
        .any(|l| l == r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#));
}
