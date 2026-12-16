//! Construction and timing for the retained preview owner.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefinementMode {
    Active,
    Deferred,
    Navigating,
    Covered,
    Empty,
}

pub struct SelectionPreview {
    pub(crate) port: Port,
    pub(crate) outbox: Outbox,
    pub(crate) pending: Option<Frame>,
    pub(crate) manual_subject: Option<Subject>,
    pub(crate) drawn: Option<Frame>,
    pub(super) document_inks: Option<crate::palette::Theme>,
    pub(crate) visible: bool,
    pub(crate) mode: crate::window::startup::View,
    pub(crate) class: Option<(String, String)>,
    pub(crate) rect: Rc<RefCell<Option<gpui::Bounds<gpui::Pixels>>>>,
    pub(crate) frame_rect: Rc<RefCell<Option<gpui::Bounds<gpui::Pixels>>>>,
    pub(crate) play_rect: Rc<RefCell<Option<gpui::Bounds<gpui::Pixels>>>>,
    pub(crate) width: f32,
    pub(super) list_drag_width: Option<f32>,
    pub(super) picture_resize: super::quality::ResizeSettle,
    pub(super) navigation_commit: Option<usize>,
    pub(crate) height: f32,
    pub(crate) catalog: Arc<flea::i18n::I18n>,
    pub(crate) face: crate::list::Typeface,
    pub(crate) corner: f32,
    pub(crate) full_facts: bool,
    pub(crate) automatic: bool,
    pub(crate) refinement_mode: RefinementMode,
    pub(crate) media_backend: Option<Rc<dyn crate::g2::media_preview::engine::Backend>>,
    pub(crate) caches: crate::g2::media_preview::surface::Caches,
    pub(crate) loading_mark: Rc<crate::feedback::spinner::Crawl>,
    pub(crate) epoch: Instant,
    pub(crate) timer: Option<(u64, Task<()>)>,
    pub(crate) gif: Option<crate::gif_clock::GifClock>,
    pub(crate) retired: Vec<Frame>,
    pub(crate) focus: gpui::FocusHandle,
    pub(crate) frames: Rc<RefCell<frame_feedback::Frames>>,
    pub(crate) frame_feedback: Option<Subscription>,
    // The plugin host watch, the last frame generation a previewer was asked about, and that ask.
    pub(crate) previewer: (Option<Subscription>, u64, Option<Task<()>>),
}

impl SelectionPreview {
    pub(crate) fn new(
        port: Port,
        catalog: Arc<flea::i18n::I18n>,
        face: crate::list::Typeface,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = Self {
            port,
            outbox: Rc::default(),
            pending: None,
            manual_subject: None,
            drawn: None,
            document_inks: None,
            visible: false,
            mode: crate::window::startup::View::List,
            class: None,
            rect: Rc::default(),
            frame_rect: Rc::default(),
            play_rect: Rc::default(),
            width: 0.,
            list_drag_width: None,
            picture_resize: Default::default(),
            navigation_commit: None,
            height: 0.,
            catalog,
            face,
            corner: 0.,
            full_facts: false,
            automatic: true,
            refinement_mode: RefinementMode::Active,
            media_backend: None,
            caches: Default::default(),
            loading_mark: Rc::default(),
            epoch: cx.background_executor().now(),
            timer: None,
            gif: None,
            retired: Vec::new(),
            focus: cx.focus_handle(),
            frames: Rc::default(),
            frame_feedback: None,
            previewer: (None, 0, None),
        };
        view.port.0.borrow_mut().clock = Some(observation::Clock {
            executor: cx.background_executor().clone(),
            origin: view.epoch,
        });
        view
    }
    pub(crate) fn now(&self, cx: &gpui::App) -> u64 {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.epoch)
            .as_millis() as u64
    }
    pub fn mounted_kind(&self) -> Option<(&Kind, &Mounted)> {
        self.drawn.as_ref().map(|f| (&f.kind, &f.mounted))
    }

    /// Automatic loading off leaves the column empty until the selection is explicitly loaded.
    pub(crate) fn manual_empty(&self, frame: &Frame) -> bool {
        frame.manual && !self.automatic
    }
}
