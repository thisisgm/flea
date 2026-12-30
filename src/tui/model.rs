#[path = "model_sizes.rs"]
mod sizes;

use flea::bytename::ExactText as _;
use super::wire::{count, flag, number, text, word, Wire};
use crate::jsondoc::Json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::PathBuf;

#[derive(Clone, Default)]
pub struct Row {
    pub name: String,
    pub directory: bool,
    pub size: usize,
    pub mode: usize,
    pub link: String,
    pub kind: String,
    pub thumbnail: bool,
    pub modified: i64,
    pub birth: Option<i64>,
    pub icon: String,
}
impl Row {
    // A symlink the backend resolved to a folder carries d false but browses in like one, as the window's rows do.
    pub fn folder(&self) -> bool {
        flea::ui_logic_picker_portal::directory(self.directory, self.mode as u32, &self.icon)
    }
    // The name a person reads: the lossy spelling of a name that is not UTF-8, never its exact tail.
    pub fn shown(&self) -> std::borrow::Cow<'_, str> {
        flea::bytename::display(&self.name)
    }
    pub fn is_pdf(&self) -> bool {
        !self.directory && self.link.is_empty()
            && std::path::Path::new(&*self.shown()).extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    }

    pub fn parse(row: &Json, kinds: &[Json]) -> Self {
        Self {
            name: text(row, "n").into(),
            directory: flag(row, "d"),
            size: count(row, "s"),
            mode: count(row, "p"),
            link: text(row, "l").into(),
            thumbnail: flag(row, "t"),
            modified: row.get("m").and_then(Json::as_f64).unwrap_or(0.0) as i64,
            birth: row.get("b").and_then(Json::as_f64).map(|v| v as i64),
            icon: text(row, "i").into(),
            kind: kinds
                .get(count(row, "k"))
                .and_then(Json::as_str)
                .unwrap_or("")
                .into(),
        }
    }

    pub(in crate::tui) fn parse_with_source(row: &Json, kinds: &[Json]) -> (Self, Option<String>) {
        let source = text(row, "source");
        (Self::parse(row, kinds), (!source.is_empty()).then(|| source.into()))
    }
}
#[derive(Clone)]
pub struct Tab {
    pub path: PathBuf,
    pub cursor: usize,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
}
pub struct NavigationBefore {
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub tab: usize,
    pub tabs: Option<Vec<Tab>>,
    pub tab_change: bool,
}
#[derive(Default)]
pub struct Deletion {
    pub token: usize,
    pub count: usize,
    pub destructive: bool,
    pub scroll: usize,
}
pub struct Model {
    pub font_marks: bool,
    pub force_text_marks: bool,
    pub disk_path: PathBuf,
    fs_requested: Option<PathBuf>,
    pub disk_fs: String,
    pub disk_free: usize,
    pub disk_class: String,
    pub(super) folder_items: bool,
    pub folder_sizes: BTreeMap<usize, (usize, bool)>,
    size_pending: BTreeSet<usize>,
    size_view: (PathBuf, usize, usize, String),
    size_at: std::time::Instant,
    pub empty_at: std::time::Instant,
    pub scrolled_at: Option<std::time::Instant>,
    pub preview_rows: Vec<Row>,
    pub preview_rows_generation: usize,
    pub preview_refusal: String,
    pub text_lines: Vec<(Option<usize>, String)>,
    pub text_gutter: usize,
    pub last_directory: Option<PathBuf>,
    pub choosing: bool,
    pub choose_pending: bool,
    pub choose_count: usize,
    pub chosen: Option<Vec<String>>,
    pub no_cwd: bool,
    pub edit_file: Option<PathBuf>,
    pub parity17: super::parity17::State,
    pub capabilities: super::capabilities::Capabilities,
    pub path: PathBuf,
    pub pending: Option<PathBuf>,
    // The loop keeps the previous frame, so the rows under the cursor are not drawn yet.
    pub held: bool,
    pub rows: BTreeMap<usize, Row>,
    pub(in crate::tui) row_sources: BTreeMap<usize, String>,
    pub(in crate::tui) rows_rev: u64,
    pub parents: Vec<Row>,
    peek_sent: Option<PathBuf>,
    pub total: usize,
    pub cursor: usize,
    pub top: usize,
    pub height: usize,
    #[cfg(test)]
    pub(in crate::tui) body_cells: usize,
    pub hidden: bool,
    pub sort: String,
    pub detail: super::detail::Detail,
    pub reverse: bool,
    pub folders_first: bool,
    pub group_by_kind: bool,
    pub selected: BTreeSet<usize>,
    pub selected_rows: BTreeMap<usize, Row>,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub error: String,
    pub errors: VecDeque<String>,
    pub error_at: std::time::Instant,
    pub(super) error_generation: u64,
    // The errors the shown preview posted, each marked when its page posted it, taken back when the preview moves on.
    pub preview_errors: Vec<(String, bool)>,
    pub message: String,
    pub message_at: std::time::Instant,
    pub find: super::contents::State,
    pub search: String,
    pub search_query: String,
    pub searching: bool,
    pub search_from: Option<PathBuf>,
    pub transfer: String,
    pub pending_clipboard: bool,
    // Keep the untagged paths request pending until its cancelled reply drains.
    pub discard_clipboard: bool,
    pub clipboard: Vec<String>,
    pub cut: bool,
    pub preview: Vec<String>,
    pub preview_display: Vec<String>,
    pub preview_body: String,
    pub preview_reader: super::preview::Reader,
    pub preview_metadata: Vec<String>,
    pub preview_line_count: usize,
    pub preview_layout_scroll: usize,
    pub preview_layout_height: usize,
    pub preview_body_bytes: usize,
    pub preview_width: usize,
    pub preview_layout_generation: usize,
    pub preview_path: PathBuf,
    pub preview_visible: bool,
    pub preview_auto: bool,
    pub preview_loaded: bool,
    pub preview_focus: bool,
    pub quicklook: bool,
    pub quicklook_info: bool,
    pub sheet: bool,
    pub properties: Option<Vec<(String, String)>>,
    pub action_id: usize,
    pub menu: bool,
    pub menu_cursor: usize,
    pub menu_top: usize,
    pub menu_ready: bool,
    pub menu_action: String,
    pub menu_path: PathBuf,
    pub menu_directory: bool,
    pub menu_count: usize,
    pub menu_view: super::render::menu_layout::View,
    // Whether Hyprland rounds its windows, so a card or menu frame rounds its corners to match.
    pub rounded: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub i18n: crate::i18n::I18n,
    pub locale_revision: u64,
    pub keycaps: Option<flea::keys::display::KeycapSnapshot>,
    pub keycap_labels: std::collections::HashMap<String, String>,
    pub words: super::words::Held,
    pub search_scanned: usize,
    pub editor: Option<super::editor::Editor>,
    pub preset: String,
    pub hints: super::keymap::Hints,
    pub player: Option<super::media::Player>,
    pub pdf: Option<super::pdf::Pdf>,
    pub model3d: super::model3d::State,
    pub model3d_palette: flea::ui_logic_model_preview::color::Palette,
    pub preview_scroll: usize,
    pub image_file: Option<PathBuf>,
    // The cursor row's probed width, height and length in ms, once its meta answer lands.
    pub media_probe: Option<(usize, usize, usize)>,
    pub thumb_index: Option<usize>,
    pub filter: String,
    pub name_filter: super::filter::Matches,
    pub restore_cursor: Option<usize>,
    pub restore_path: Option<PathBuf>,
    // Set by a re-sort press, kept across its replies, spent by a cursor move, a new listing request or a -1 answer.
    pub sort_anchor: Option<PathBuf>,
    // Where settings persist; None in tests, so no test writes the user's state.
    pub store: Option<crate::uistore::Store>,
    pub sheet_top: usize,
    pub transfer_id: usize,
    pub job_status: super::jobstatus::Status,
    pub preview_state: super::pane_state::State,
    pub transfer_total: usize,
    pub progress_percent: Option<usize>,
    pub transfer_moving: bool,
    pub quit: bool,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub wrap: bool,
    pub navigation_before: Option<NavigationBefore>,
    pub columns: usize,
    pub completion: String,
    pub completer: super::completion::Completion,
    pub jump: super::jump::Jump,
    pub fuzzy_jump: super::fuzzy_jump::FuzzyJump,
    pub places: super::places::State,
    pub preview_failed: Option<PathBuf>,
    pub playback: Option<(PathBuf, f64, bool)>,
    pub taildrop: super::taildrop::Taildrop,
    pub taildrop_target: Option<super::taildrop::Peer>,
    pub last_click: Option<(PathBuf, std::time::Instant)>,
    pub drag_anchor: Option<usize>,
    pub key_arm: String,
    pub trash_armed_at: Option<std::time::Instant>,
    pub(in crate::tui) key_arm_targets: Option<super::relist::ArmTargets>,
    pub preview_generation: usize,
    pub preview_requested: usize,
    pub preview_children: Option<PathBuf>,
    pub(super) pending_launches: super::launch::Pending,
    pub launches: Vec<(String, std::process::Child)>,
    pub bulk: Option<super::batch::Batch>,
    pub deletion: Option<Deletion>,
    pub combining: super::combine::State,
    pub converting: super::convert::State,
    pub printing: super::print::State,
    pub restore_marks: BTreeMap<PathBuf, Row>,
    pub restore_selection: BTreeSet<PathBuf>,
    pub restore_id: usize,
    pub delete_marks: BTreeMap<PathBuf, Row>,
    pub prompts: super::prompts::Prompts,
    pub relist: super::relist::Relist,
}
// "Renamed 1 item · Undo reverts one", the bulk completion line next_rename reports.
#[cfg(test)]
fn bulk_done_line(completed: usize, cancelled: bool) -> String {
    super::words::Text::Plural(if cancelled { "tui.model.bulk_stopped" } else { "tui.model.bulk_done" }, completed, vec![]).to_string()
}
#[path = "model_init.rs"]
mod init;
#[path = "model_listing.rs"]
mod listing;
#[path = "model_replies.rs"]
mod replies;
#[path = "model_operation_replies.rs"]
mod operation_replies;

impl Model {
    pub fn new(path: PathBuf, settings: &Json) -> Self {
        #[cfg(not(test))]
        let i18n = crate::i18n::I18n::default();
        #[cfg(test)]
        let i18n = crate::i18n::test_catalogs::english();
        Self::with_catalog(path, settings, i18n)
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
