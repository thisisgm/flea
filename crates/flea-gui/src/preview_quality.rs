//! Physical-pixel refinement, retaining the first picture while bounded workers draw its replacement.
mod frame_edges;
mod helper;
mod readiness;
mod render;
pub(crate) mod reuse;
pub(crate) use readiness::{media_ready, pdf_ready};
#[cfg(test)]
mod tests;
use gpui::{App, Context, RenderImage, Window};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

// At most two refinement renders at once, and always one fewer than gpui's background threads, since a render can wait out a helper's deadline.
const WORKERS: usize = 2;
thread_local! {
    static PERMITS: (async_channel::Sender<()>, async_channel::Receiver<()>) = permits();
}

#[derive(Clone)]
pub(crate) struct Request {
    pub path: PathBuf,
    pub size: (u32, u32),
    pub version: (u64, i64),
    current: Arc<AtomicBool>,
    seed: Arc<Mutex<Option<Arc<RenderImage>>>>,
}
type Picture = Result<Arc<RenderImage>, ()>;

async fn decode(
    request: Request,
    pool: (async_channel::Sender<()>, async_channel::Receiver<()>),
) -> Picture {
    pool.1.recv().await.map_err(|_| ())?;
    let _held = Permit(pool.0);
    if !request.current.load(Ordering::Acquire) {
        return Err(());
    }
    let _source = crate::g2::quick_look_overlay::photo_source::hold(&request.path);
    let identity = reuse::file_identity(&request.path);
    let picture = render::run(&request)?;
    if !request.current.load(Ordering::Acquire) {
        return Err(());
    }
    reuse::keep(
        &request.path,
        request.version,
        request.size,
        &picture,
        identity,
    );
    Ok(picture)
}

fn permits() -> (async_channel::Sender<()>, async_channel::Receiver<()>) {
    // Each App thread owns its pool so returning a permit never wakes another App's executor.
    let threads = std::thread::available_parallelism().map_or(2, |count| count.get().max(2));
    let workers = WORKERS.min(threads - 1);
    let (send, receive) = async_channel::bounded(workers);
    for _ in 0..workers {
        send.try_send(()).unwrap();
    }
    (send, receive)
}
struct Permit(async_channel::Sender<()>);
impl Drop for Permit {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

/// The size a refined picture was made from, so a picture's own refinement never resizes its next request.
#[derive(Default)]
pub(crate) struct Basis(Option<(std::sync::Weak<RenderImage>, (u32, u32))>);
impl Basis {
    /// The picture's own size, or the size of the picture it replaced when this basis made it.
    pub fn of(&self, picture: &Arc<RenderImage>) -> (u32, u32) {
        match &self.0 {
            Some((made, size)) if std::ptr::eq(made.as_ptr(), Arc::as_ptr(picture)) => *size,
            _ => {
                let size = picture.size(0);
                (size.width.0.max(0) as u32, size.height.0.max(0) as u32)
            }
        }
    }
    /// Records that `picture` replaced one of `size`; the weak reference keeps its address from reuse.
    pub fn made(&mut self, picture: &Arc<RenderImage>, size: (u32, u32)) {
        self.0 = Some((Arc::downgrade(picture), size));
    }
}

#[derive(Default)]
pub(crate) struct Refinement {
    pub requested: Option<Request>,
    pub ready: bool,
    pub basis: Basis,
    notification: Option<gpui::Task<()>>,
    result: Option<Rc<RefCell<Option<Picture>>>>,
}
impl Refinement {
    pub fn clear(&mut self, _: &mut App) {
        self.cancel();
    }
    /// Stops the request and releases its result.
    pub fn cancel(&mut self) {
        self.ready = false;
        self.notification = None;
        self.result = None;
        if let Some(request) = self.requested.take() {
            request.current.store(false, Ordering::Release);
        }
    }
    pub fn poll<T: 'static>(
        &mut self,
        path: PathBuf,
        size: (u32, u32),
        version: (u64, i64),
        _window: &mut Window,
        cx: &mut Context<T>,
    ) -> Option<Result<Arc<RenderImage>, ()>> {
        self.poll_with_seed(path, size, version, None, _window, cx)
    }
    pub fn poll_with_seed<T: 'static>(
        &mut self,
        path: PathBuf,
        size: (u32, u32),
        version: (u64, i64),
        seed: Option<Arc<RenderImage>>,
        _window: &mut Window,
        cx: &mut Context<T>,
    ) -> Option<Result<Arc<RenderImage>, ()>> {
        if self
            .requested
            .as_ref()
            .is_none_or(|old| old.path != path || old.size != size || old.version != version)
        {
            self.clear(cx);
            let request = Request {
                path,
                size,
                version,
                current: Arc::new(AtomicBool::new(true)),
                seed: Arc::new(Mutex::new(seed)),
            };
            let primed = reuse::kept(&request.path, request.version)
                .filter(|(size, _)| *size == request.size)
                .map(|(_, image)| Ok(image));
            let result = Rc::new(RefCell::new(primed));
            if result.borrow().is_none() {
                let (send, receive) = async_channel::bounded(1);
                let job = request.clone();
                let pool = PERMITS.with(Clone::clone);
                let work = cx.background_executor().spawn(async move {
                    let picture = decode(job.clone(), pool).await;
                    if let Ok(mut seed) = job.seed.lock() {
                        seed.take();
                    }
                    let _ = send.send(picture).await;
                });
                let result = Rc::clone(&result);
                self.notification = Some(cx.spawn(async move |this, cx| {
                    let _work = work;
                    if let Ok(picture) = receive.recv().await {
                        *result.borrow_mut() = Some(picture);
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }
                }));
            }
            if let Ok(mut seed) = request.seed.lock() {
                if self.notification.is_none() {
                    seed.take();
                }
            }
            self.result = Some(result);
            self.requested = Some(request);
        }
        let loaded = self.result.as_ref()?.borrow().clone();
        self.ready = matches!(loaded, Some(Ok(_)));
        loaded
    }
}
impl Drop for Refinement {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) fn physical(width: f64, height: f64, scale: f64) -> (u32, u32) {
    flea::ui_logic_preview_core::pixels::decode_size(width, height, scale, 0., 0., true)
}

/// Logical dimensions whose raster covers an integer number of device pixels.
pub(crate) fn logical_size(width: f64, height: f64, scale: f64) -> (f32, f32) {
    let (w, h) = physical(width, height, scale);
    ((w as f64 / scale) as f32, (h as f64 / scale) as f32)
}

// A drawn rect stops this far short of its device pixels, so gpui's rounding of each edge never adds one.
const SNAP_SLACK: f64 = 1. / 1024.;

/// The logical size that draws exactly `pixels` device pixels at `scale`: one image pixel to one device pixel.
pub(crate) fn own_size(pixels: (u32, u32), scale: f64) -> (f32, f32) {
    let edge = |count: u32| ((f64::from(count) - SNAP_SLACK).max(0.) / scale) as f32;
    (edge(pixels.0), edge(pixels.1))
}

/// A raster's device pixels when `scale` times its `w`x`h` pixels fit its box; at `limit` it is its source's own size.
pub(crate) fn fitted_pixels(
    w: f64,
    h: f64,
    scale: f64,
    limit: f64,
    device: f64,
) -> Option<(u32, u32)> {
    (scale >= limit).then(|| {
        (
            ((w * limit * device).round() as u32).max(1),
            ((h * limit * device).round() as u32).max(1),
        )
    })
}
