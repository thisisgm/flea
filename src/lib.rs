//! Shared, dependency-free protocol primitives for Flea frontends.
extern crate self as flea;

#[cfg(unix)]
pub mod app_scope;
#[cfg(not(unix))]
#[path = "platform/windows/app_scope.rs"]
pub mod app_scope;
pub mod argbudget;
pub mod backend_lines;
pub mod build_info;
pub mod bytename;
#[cfg(unix)]
pub mod child_output;
#[cfg(not(unix))]
#[path = "platform/windows/child_output.rs"]
pub mod child_output;
pub mod chooser_startup;
pub mod colours;
pub mod custom_icons;
pub mod desktop_font;
mod desktop_ini;
mod desktop_kde;
pub mod desktop_palette;
pub mod desktop_theme;
pub mod drive_usage;
pub mod dxf;
pub mod error;
#[cfg(unix)]
pub mod executable_file;
#[cfg(not(unix))]
#[path = "platform/windows/executable_file.rs"]
pub mod executable_file;
pub mod favourites;
#[path = "backend/fsinfo.rs"]
pub mod fsinfo;
#[cfg(test)]
mod fuzzy_test_scores;
pub mod gvfs_paths;
pub mod heap;
pub mod i18n;
#[path = "backend/imagesvg.rs"]
pub mod imagesvg;
pub mod inflate;
pub mod install_paths;
pub mod ipc;
pub mod json;
pub mod jsondoc;
mod jsonstring;
pub mod keys;
pub mod launch_child;
#[cfg(unix)]
pub mod mcp;
#[cfg(not(unix))]
#[path = "platform/windows/mcp.rs"]
pub mod mcp;
#[path = "backend/aliases.rs"]
pub mod mime_aliases;
pub mod mime_dirs;
#[path = "backend/packedmap.rs"]
pub mod packedmap;
mod mount_fields;
pub mod mount_table;
pub mod oflags;
pub mod ui_logic_preview_core;
pub mod uischema;
pub mod uistate;
pub mod uistore;
#[doc(hidden)]
#[path = "update/local.rs"]
pub mod update_local;
// The library's state store checks only the ui shape; the binary reads every other document.
#[allow(dead_code)]
mod persistdoc;
pub mod plugin_runtime;
#[cfg(target_os = "linux")]
pub mod prefetch;
#[cfg(not(target_os = "linux"))]
#[path = "platform/portable/prefetch.rs"]
pub mod prefetch;
/// The compile-time OS delegate backend (Windows, macOS, Linux delegate tests, and portable fallback).
#[cfg(any(windows, target_os = "macos", test))]
pub mod native;
#[cfg(windows)]
#[path = "platform/windows/native/mod.rs"]
mod platform_os;
#[cfg(target_os = "macos")]
#[path = "platform/macos/native/mod.rs"]
mod platform_os;
#[cfg(all(test, target_os = "linux"))]
#[path = "platform/linux/native/mod.rs"]
mod platform_os;
#[cfg(all(
    test,
    not(any(windows, target_os = "macos", target_os = "linux"))
))]
#[path = "platform/portable/mod.rs"]
mod platform_os;
pub mod preview_model;
pub mod preview_resize;
#[cfg(test)]
mod proptest_support;
// forkjail ends a job child here, the one place Flea signals by pid.
#[cfg(unix)]
pub mod procsignal;
#[cfg(not(unix))]
#[path = "platform/windows/procsignal.rs"]
pub mod procsignal;
// The thumbnail worker and the GUI's preview worker fork their confined children with forkjail, answering over fdpass.
#[cfg(unix)]
pub mod fdpass;
#[cfg(not(unix))]
#[path = "platform/windows/fdpass.rs"]
pub mod fdpass;
#[cfg(unix)]
pub mod forkjail;
#[cfg(not(unix))]
#[path = "platform/windows/forkjail.rs"]
pub mod forkjail;
pub mod protocol;
pub mod qscrash;
pub mod rawname;
#[cfg(unix)]
pub mod rawthumb;
#[cfg(not(unix))]
#[path = "platform/windows/rawthumb.rs"]
pub mod rawthumb;
pub mod relistpace;
pub mod runharden;
pub mod runtime_program;
pub mod sandbox_layout;
pub mod shelfplugin;
pub mod taildrop_send;
pub mod tailnet_address;
pub mod terminal_launch;
pub mod textdecode;
pub mod theme;
pub mod tiffbudget;
#[cfg(unix)]
pub mod trash_monitor;
#[cfg(not(unix))]
#[path = "platform/windows/trash_monitor.rs"]
pub mod trash_monitor;
#[cfg(unix)]
pub mod udiskierule;
#[cfg(not(unix))]
#[path = "platform/windows/udiskierule.rs"]
pub mod udiskierule;
pub mod ui_logic_archive_flash;
pub mod ui_logic_context_menus;
pub mod ui_logic_custom_actions;
pub mod ui_logic_device_rail;
pub mod ui_logic_doc_preview;
pub mod ui_logic_drag_drop;
pub mod ui_logic_file_clipboard;
pub mod ui_logic_file_ops;
pub mod ui_logic_file_search;
pub mod ui_logic_listing_filter;
pub mod ui_logic_media_preview;
pub mod ui_logic_model_preview;
pub mod ui_logic_network_shares;
pub mod ui_logic_open_with_properties;
pub mod ui_logic_picker_listing;
pub mod ui_logic_picker_portal;
pub mod ui_logic_plugin_settings;
pub mod ui_logic_print_convert;
pub mod ui_logic_rail_places;
pub mod ui_logic_rclone_send;
pub mod ui_logic_send_share;
pub mod ui_logic_settings_pages;
pub mod ui_logic_status_feedback;
pub mod ui_logic_trash_browser;
mod uimigrate;
mod uiplugins;
pub mod userfile;
pub mod vulkan_env;

// The catalog and locale API shares the backend's regular-file and wall-clock primitives.
pub mod backend {
    #[cfg(test)]
    pub mod fifotest;
    #[cfg(test)]
    pub mod nearbyrows;
    pub mod netfs;
    pub mod networkaddress;
    // Quick Look reads a picture's header beside its meta ask, so the picture draws before the reply.
    pub mod imagesize;
    pub mod rastertemp;
    pub mod regfile;
    #[cfg(test)]
    pub mod testdir;
    pub mod trashdate;
}
