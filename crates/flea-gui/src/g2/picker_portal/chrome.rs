//! Chooser chrome state shared by navigation, focus, filters and the mounted listing views.
use super::Picker;
use gpui::{Context, Entity, FocusHandle};

/// What Escape does first for the Save name, as the footer names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum NameEscape {
    #[default]
    Cancels,
    Normal,
}

pub struct Chrome {
    pub keyboard: crate::window::input::Keyboard,
    pub preset: String,
    pub probe: crate::g2::settings_pages::probe::Probe,
    pub focused: Option<&'static str>,
    pub(super) name_escape: NameEscape,
    pub rail_focus: Option<FocusHandle>,
    pub back: FocusHandle,
    pub up: FocusHandle,
    pub filter: FocusHandle,
    pub cancel: FocusHandle,
    pub answer: FocusHandle,
    pub new_folder: FocusHandle,
    pub history: Vec<String>,
    pub ahead: Vec<String>,
    pub(super) navigation: super::navigation::Navigation,
    pub menu: Option<usize>,
    pub menu_view: Option<Entity<crate::g2::picker_listing::chrome::ChipMenu>>,
    // The last chip menu, kept drawn through its 140 ms close fade.
    pub filter_subscription: Option<gpui::Subscription>,
    pub filter_close: Option<gpui::Subscription>,
    pub folder_request: Option<String>,
    // New Folder's card while open (0401-picker-new-folder): field, parent, refusal, buttons and pointer.
    pub folder: Option<Entity<super::filename::Filename>>,
    pub folder_parent: String,
    pub folder_error: String,
    pub folder_cancel: FocusHandle,
    pub folder_create: FocusHandle,
    pub folder_pointer: crate::g2::file_ops::view::Pointer,
    pub folder_edits: Option<gpui::Subscription>,
    pub restore: Option<FocusHandle>,
    pub was_submitting: bool,
    pub restore_path: Option<String>,
    pub reopen_path: bool,
    // The last left press on a chrome mark, so a release after a long press never navigates (EY-200).
    pub pressed_at: Option<std::time::Instant>,
}

impl Chrome {
    pub fn new(cx: &mut Context<Picker>) -> Self {
        Self {
            keyboard: Default::default(),
            preset: "default".into(),
            probe: Default::default(),
            focused: None,
            name_escape: Default::default(),
            rail_focus: None,
            back: cx.focus_handle(),
            up: cx.focus_handle(),
            filter: cx.focus_handle(),
            cancel: cx.focus_handle(),
            answer: cx.focus_handle(),
            new_folder: cx.focus_handle(),
            history: Vec::new(),
            ahead: Vec::new(),
            navigation: Default::default(),
            menu: None,
            menu_view: None,
            filter_subscription: None,
            filter_close: None,
            folder_request: None,
            folder: None,
            folder_parent: String::new(),
            folder_error: String::new(),
            folder_cancel: cx.focus_handle(),
            folder_create: cx.focus_handle(),
            folder_pointer: Default::default(),
            folder_edits: None,
            restore: None,
            was_submitting: false,
            restore_path: None,
            reopen_path: false,
            pressed_at: None,
        }
    }
}

impl Picker {
    pub fn user_set_view(&mut self, mode: &str, cx: &mut Context<Self>) {
        if self.accept_state().submitting()
            || self.folder_busy()
            || (mode == "grid"
                && self.search.owner.active()
                && self.search.owner.session.kind == flea::ui_logic_file_search::Kind::Contents)
            || self.browse.listing.read(cx).view_mode() == mode
        {
            return;
        }
        self.set_view(mode, cx);
        self.persist_picker_view(mode, cx);
    }

    // Any view set before the settings land wins over the remembered one.
    pub fn set_view(&mut self, mode: &str, cx: &mut Context<Self>) {
        self.preferences.view_chosen = true;
        self.browse.listing.update(cx, |listing, cx| {
            listing.set_view(mode);
            cx.notify();
        });
        cx.notify();
    }
}
