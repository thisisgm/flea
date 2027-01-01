//! Native window host and composition interfaces shared by later surfaces.
pub(crate) mod activation;
pub(crate) mod chrome_move;
#[cfg(test)]
mod chrome_move_tests;
pub mod columns;
pub mod composition;
pub(crate) mod devices;
pub(crate) mod dispatch;
mod dual_edge;
#[cfg(test)]
mod dual_edge_tests;
mod events;
pub(crate) mod external_action;
pub(crate) mod external_action_ipc;
#[cfg(test)]
mod filesystem_class_tests;
pub(crate) mod filter;
pub(crate) mod first_frame;
mod folder_follow;
pub(crate) mod frame_feedback;
mod frame_style;
pub(crate) mod glass;
pub mod glass_tag;
mod gpu_report;
#[cfg(test)]
mod grid_picture_class_tests;
pub mod icon_sync;
#[cfg(test)]
mod idle_notify_tests;
pub mod input;
pub(crate) mod jump;
pub(crate) mod key_delivery;
#[cfg(test)]
mod leak_tests;
pub mod lifecycle;
#[path = "../list/join.rs"]
mod list_join;
pub(crate) mod list_preview;
mod list_preview_divider;
pub mod locale;
#[cfg(test)]
mod locale_tests;
#[cfg(test)]
mod loop4_keys_tests;
#[cfg(test)]
mod loop4_modals_tests;
#[cfg(test)]
mod loop4_r3_tests;
pub(crate) mod motion_frame;
#[cfg(test)]
#[path = "../name_tip/shell_tests.rs"]
mod name_tip_tests;
pub mod navigate;
pub mod network;
pub(crate) mod network_peek;
pub(crate) mod open_with;
pub(crate) mod outline;
pub(crate) mod output;
pub mod overlay;
pub(crate) mod pane;
mod paste_image;
pub(crate) mod paste_offer;
mod paste_path;
pub(crate) mod path_host;
pub(crate) mod permissions;
#[cfg(test)]
mod permissions_tests;
mod presentation;
mod preview_facts;
mod preview_input;
mod preview_locale;
pub(crate) mod properties;
pub(crate) mod quick_look;
pub mod rail;
pub(crate) mod recent;
pub(crate) mod rename;
mod render;
pub(crate) mod render_settings;
pub(crate) mod retry;
pub mod root;
pub(crate) mod run_card;
pub(crate) mod search;
pub mod selection_preview;
pub mod settings;
pub(crate) mod sidebar_edge;
mod sniff;
pub mod startup;
#[cfg(test)]
mod startup_settled_tests;
pub mod startup_work;
mod state_reload;
pub(crate) mod status;
mod status_undo;
pub(crate) mod surfaces;
pub(crate) mod tailnet;
mod tailnet_menu;
#[path = "../state/text_input.rs"]
pub(crate) mod text_input;
#[cfg(test)]
mod tight_window_tests;
pub(crate) mod title_band;
mod transitions;
mod unlock;
pub(crate) mod user_key_goto;
pub(crate) mod user_keys;
#[cfg(test)]
mod user_keys_replace_tests;
#[cfg(test)]
pub(crate) mod user_keys_tests;
#[cfg(test)]
mod vf6_tests;
#[cfg(test)]
mod view_transition_atomicity_tests;
pub(crate) mod window_controls;

#[cfg(test)]
pub(crate) mod fixchrome_tests;
#[cfg(test)]
mod fixreaders_cohesion_tests;
#[cfg(test)]
mod u07_chrome_tests;
#[cfg(test)]
mod u07_motion_tests;
#[cfg(test)]
mod u07_tests;
#[cfg(test)]
mod uish2a_capture_tests;

use crate::{ipc::server::Event, state::Shell};
pub use first_frame::set_prefetch_target;
use gpui::{
    px, size, App, AppContext, Entity, Render, Task, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use root::Root;
use startup::Launch;

/// The app id, which Hyprland reports as the class of this app's windows.
pub const APP_ID: &str = "com.thisisgm.flea";

/// Opens a window on the next foreground turn with its refusal as text; dropping the task first cancels it.
pub fn opening<V: 'static + Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<Result<WindowHandle<V>, String>> {
    let opened = cx.open_window(options, build);
    cx.spawn(async move |_| opened.await.map_err(|error| error.to_string()))
}

pub fn open(
    launch: Launch,
    locale: locale::Snapshot,
    events: async_channel::Receiver<Event>,
    cx: &mut App,
) -> Task<Result<WindowHandle<Root>, String>> {
    open_following(
        launch,
        Default::default(),
        locale,
        events,
        Default::default(),
        |_, _, _| {},
        cx,
    )
}

/// Opens the main window; `follow` subscribes the shell inside the build, before the first frame.
pub fn open_following(
    launch: Launch,
    work: startup_work::StartupWork,
    locale: locale::Snapshot,
    events: async_channel::Receiver<Event>,
    premap: glass_tag::Premap,
    follow: impl FnOnce(&mut Shell, &mut Window, &mut gpui::Context<Shell>) + 'static,
    cx: &mut App,
) -> Task<Result<WindowHandle<Root>, String>> {
    let title = locale.catalog.tr("app.name");
    // Every empty hero reads Settings > View's two empty folder rows, and every row Highlight on hover, from the first frame.
    crate::g2::status_feedback::hero::EmptyLook::apply(&launch.settings.data, cx);
    crate::list::hover_wash::HoverWash::apply(&launch.settings.data, cx);
    let appearance = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default()
        .glass
        .appearance();
    let options = WindowOptions {
        window_background: appearance,
        app_id: Some(APP_ID.into()),
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(900.), px(startup_work::WINDOW_HEIGHT)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        sustain_high_rate_presents: false,
        ..Default::default()
    };
    let build = move |window: &mut Window, cx: &mut App| {
        glass::mount(window, appearance, cx);
        if std::env::var_os("FLEA_GUI_RENDER_DIAGNOSTICS").is_some()
            && let Some(specs) = window.gpu_specs()
        {
            eprintln!(
                "flea-render: device={:?} driver={:?} info={:?} software={}",
                specs.device_name, specs.driver_name, specs.driver_info, specs.is_software_emulated
            );
        }
        window.set_rem_size(crate::list::Typeface::omarchy_default().body);
        // The stored Animations row holds from the first frame; the settings worker's later reads keep it current.
        crate::motion::follow_settings(&launch.settings.data, cx);
        let shell = cx.new(|cx| Shell::new_with_work(launch, work, locale, events, window, cx));
        first_frame::arm(&shell, window, cx);
        shell.update(cx, |shell, cx| {
            shell.follow_settings(window, cx);
            // Locale and presentation subscribe here, so no reload published before the first frame is missed.
            follow(shell, window, cx);
        });
        gpu_report::start(&shell, window, cx);
        let weak = shell.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |shell, cx| {
                shell.forget_file_drags(window, cx);
                shell.carry_window_ended(window, cx);
                shell.close(window, cx);
            })
            .is_err()
        });
        cx.new(|_| Root { shell })
    };
    premap.before_open(cx, move |cx| opening(options, cx, build))
}

#[cfg(test)]
mod columns_hover_uish_tests;
#[cfg(test)]
mod columns_key_repeat_tests;
#[cfg(test)]
pub(crate) mod columns_tests;
#[cfg(test)]
mod columns_uish_tests;
#[cfg(test)]
mod cursor_focus_uish_tests;
#[cfg(test)]
mod i50_ime_tests;
#[cfg(test)]
mod ipc_cold_tests;
#[cfg(test)]
#[path = "../list/join_tests.rs"]
mod list_tests;
#[cfg(test)]
mod load_delay_tests;
#[cfg(test)]
mod media_volume_tests;
#[cfg(test)]
mod modal_tests;
#[cfg(test)]
mod native_reader_tests;
#[cfg(test)]
mod omi_views_tests;
#[cfg(test)]
mod output_tests;
#[cfg(test)]
mod overlay_escape_tests;
#[cfg(test)]
mod overlay_tests;
#[cfg(test)]
mod presentation_fault_tests;
#[cfg(test)]
mod presentation_tests;
#[cfg(test)]
mod rate_atomic_tests;
#[cfg(test)]
mod scrollkeys_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod status_selection_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod surfaces_tests;
#[cfg(test)]
mod text_size_keys_tests;
#[cfg(test)]
mod transition_tests;
#[cfg(test)]
mod trash_monitor_status_tests;

#[cfg(test)]
mod dual_join_tests;

#[cfg(test)]
mod gcomp_tests;
#[cfg(test)]
mod view_tests;
#[cfg(test)]
#[rustfmt::skip]
mod u07_drag_review_tests;

#[cfg(test)]
mod ey200_long_press_tests;
#[cfg(test)]
mod u07_tap_tests;

#[cfg(test)]
mod native31_tests;

#[cfg(test)]
mod caption_loop_tests;
#[cfg(test)]
mod glass_rule_tests;
#[cfg(test)]
mod glass_tag_tests;

#[cfg(test)]
mod bar_cohesion_tests;
#[cfg(test)]
mod glass_tests;
#[cfg(test)]
mod pb_tags_tests;

pub(crate) mod git_status;
pub(crate) mod preview_text_selection;

mod backend_recovery;
