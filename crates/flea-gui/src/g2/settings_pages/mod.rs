//! Settings and the keyboard sheet: the panel's state and drawing over the core's rows, edits, search and sheet ranking.
#[cfg(test)]
mod about_logo_gap64_tests;
#[cfg(test)]
mod board_strings;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod card_height_tests;
#[cfg(all(test, target_os = "linux"))]
mod checkbox_tests;
mod choice_menu;
#[cfg(test)]
mod choice_tests;
#[cfg(test)]
mod choice_title_band_tests;
pub mod claim;
#[cfg(test)]
mod column_tests;
#[cfg(test)]
mod command_palette_audit_tests;
#[cfg(test)]
mod command_palette_menu_tests;
#[cfg(test)]
mod command_palette_paste_and_rail_tests;
#[cfg(test)]
mod command_palette_rail_focus_tests;
#[cfg(test)]
mod command_palette_regression_tests;
#[cfg(test)]
mod command_palette_tests;
#[cfg(test)]
mod command_palette_unbound_tests;
#[cfg(test)]
mod contrast_tests;
pub mod cover;
#[cfg(test)]
mod drag_mode_tests;
mod draw;
#[cfg(test)]
mod folder_size_tests;
pub mod geometry;
#[cfg(test)]
mod geometry_tests;
pub(crate) mod glyphs;
mod head_marks;
pub(crate) mod hint_bidi;
#[cfg(test)]
mod hover_tests;
mod icon_packs;
#[cfg(test)]
mod ime_tests;
pub(crate) mod input;
#[cfg(test)]
mod input_accessibility_tests;
mod input_host;
#[cfg(test)]
mod key_preview_atomic_tests;
#[cfg(test)]
mod key_preview_height_tests;
#[cfg(test)]
mod keymap_sheet_activation_tests;
#[cfg(test)]
mod keymap_sheet_menu_tests;
#[cfg(test)]
mod keymap_sheet_order_tests;
#[cfg(test)]
mod label_fit_tests;
#[cfg(test)]
mod label_wrap_tests;
#[cfg(test)]
mod loop9_a11y_tests;
#[cfg(test)]
mod loop9_narrow_tests;
#[cfg(test)]
mod loop9_palette_focus_tests;
pub(crate) mod marks;
#[cfg(test)]
mod narrow_choice_label_tests;
mod option_icons;
#[cfg(test)]
mod overlay_tests;
pub mod panel;
#[cfg(test)]
mod parity_fix_tests;
#[cfg(test)]
mod places_group_interaction_tests;
#[cfg(test)]
mod places_group_narrow_tests;
#[cfg(test)]
mod places_group_offscreen_tests;
#[cfg(test)]
mod places_group_polish_tests;
mod plugins;
pub mod probe;
#[cfg(test)]
mod quick_look_expanded_tests;
#[cfg(test)]
mod rail_fit_tests;
#[cfg(test)]
mod room_tests;
#[cfg(test)]
mod scroll_mounted_tests;
#[cfg(test)]
mod scroll_tests;
pub mod seams;
#[cfg(test)]
mod search_input_tests;
mod sections;
#[cfg(test)]
mod session_tests;
pub mod sheet;
#[cfg(test)]
mod sheet_board_tests;
#[cfg(test)]
mod sheet_crowded_tests;
#[cfg(test)]
mod sheet_editor_tests;
#[cfg(test)]
mod sheet_focus_tests;
#[cfg(test)]
mod sheet_keyboard_mounted_tests;
#[cfg(test)]
mod sheet_keyboard_search_tests;
#[cfg(test)]
mod sheet_keyboard_state_tests;
#[cfg(test)]
mod sheet_keycap_tests;
mod sheet_menus;
#[cfg(test)]
mod sheet_scroll_tests;
#[cfg(test)]
mod sheet_symbol_tests;
#[cfg(test)]
mod sheet_tests;
mod sheet_view;
#[cfg(test)]
mod tag_name_click_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tiny_window_reveal_tests;
#[cfg(test)]
mod tiny_window_tests;
#[cfg(test)]
mod tooltip_polish_tests;
pub mod view;
mod view_head;
#[cfg(test)]
mod view_tests;
pub(crate) mod wheel;
#[cfg(test)]
mod window_controls_wrap_tests;
#[cfg(test)]
mod word_click_tests;
pub(in crate::g2) mod wrap;

pub use panel::{Panel, Press, Side};
pub use seams::{Facts, Ink, MemoryStore, Request, Store};
pub use sheet::{Sheet, Sources};
pub use sheet_view::SheetView;
pub use view::SettingsView;
