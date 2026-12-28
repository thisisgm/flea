// Linux has its own backend, below; every other desktop runs the shared one over its adapter.
#[cfg(not(target_os = "linux"))]
fn main() {
    flea::native::main();
}

#[cfg(target_os = "linux")]
mod backend;
#[cfg(target_os = "linux")]
#[cfg(test)]
#[path = "../tests/lib/cargo_artifacts.rs"]
mod cargo_artifacts;
#[cfg(target_os = "linux")]
mod cellwidth;
#[cfg(target_os = "linux")]
mod chooser;
#[cfg(target_os = "linux")]
mod claims;
#[cfg(target_os = "linux")]
mod clip;
#[cfg(target_os = "linux")]
mod defaults;
#[cfg(target_os = "linux")]
mod desktopid;
#[cfg(target_os = "linux")]
mod mount_fields;
#[cfg(target_os = "linux")]
use flea::{error, heap};
#[cfg(target_os = "linux")]
mod gui;
#[cfg(target_os = "linux")]
#[cfg(test)]
mod heap_tests;
#[cfg(target_os = "linux")]
mod hyprkeys;
// Tests swap in a catalog module that also carries the fixture catalogs.
#[cfg(target_os = "linux")]
#[cfg(not(test))]
use flea::i18n;
#[cfg(target_os = "linux")]
#[cfg(test)]
mod i18n {
    pub use flea::i18n::{I18n, Locale, Paths};
    #[path = "test_catalogs.rs"]
    pub(crate) mod test_catalogs;
}
#[cfg(target_os = "linux")]
mod cachewrite;
#[cfg(target_os = "linux")]
mod captures;
#[cfg(target_os = "linux")]
mod favourites;
#[cfg(target_os = "linux")]
mod figurebuild;
#[cfg(target_os = "linux")]
mod figurecache;
#[cfg(target_os = "linux")]
mod figurehelper;
#[cfg(target_os = "linux")]
mod figurestore;
#[cfg(target_os = "linux")]
mod gvfsprefetch;
#[cfg(target_os = "linux")]
mod icdexclude;
#[cfg(target_os = "linux")]
mod imageopen;
#[cfg(target_os = "linux")]
mod json;
#[cfg(target_os = "linux")]
mod jsondoc;
#[cfg(target_os = "linux")]
mod jsonmembers;
#[cfg(target_os = "linux")]
mod jsonstring;
#[cfg(target_os = "linux")]
mod launchargs;
#[cfg(target_os = "linux")]
mod launcher;
#[cfg(target_os = "linux")]
mod oflags;
#[cfg(target_os = "linux")]
mod open;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(target_os = "linux")]
mod persistdoc;
#[cfg(target_os = "linux")]
mod plugincli;
#[cfg(target_os = "linux")]
use flea::prefetch;
#[cfg(target_os = "linux")]
mod procsignal;
#[cfg(target_os = "linux")]
#[cfg(test)]
mod proptest_support;
// Descriptor passing for the thumbnail worker, the backend link and the clipboard helper.
#[cfg(target_os = "linux")]
mod fdpass;
#[cfg(target_os = "linux")]
#[cfg(test)]
mod qsregistry;
#[cfg(target_os = "linux")]
mod runfile;
#[cfg(target_os = "linux")]
mod runid;
#[cfg(target_os = "linux")]
mod shelf;
#[cfg(target_os = "linux")]
mod shelfcli;
#[cfg(target_os = "linux")]
mod shelfdownloads;
#[cfg(target_os = "linux")]
mod shelfdrag;
#[cfg(target_os = "linux")]
mod shelfidentity;
#[cfg(target_os = "linux")]
mod shelflocal;
#[cfg(target_os = "linux")]
mod shelfops;
#[cfg(target_os = "linux")]
mod shelfplaces;
#[cfg(target_os = "linux")]
mod shelfplugin;
#[cfg(target_os = "linux")]
mod shelfthumb;
#[cfg(target_os = "linux")]
mod shelftrash;
#[cfg(target_os = "linux")]
mod shelfundo;
#[cfg(target_os = "linux")]
mod shelfzip;
#[cfg(target_os = "linux")]
mod summon;
#[cfg(target_os = "linux")]
mod tearoff;
#[cfg(target_os = "linux")]
mod terminal;
#[cfg(target_os = "linux")]
mod thp;
#[cfg(target_os = "linux")]
#[cfg(test)]
#[path = "../tests/lib/tiff_preview_fixtures.rs"]
mod tiff_preview_fixtures;
#[cfg(target_os = "linux")]
mod tui;
#[cfg(target_os = "linux")]
mod uimigrate;
#[cfg(target_os = "linux")]
mod uiplugins;
#[cfg(target_os = "linux")]
mod uischema;
#[cfg(target_os = "linux")]
mod uistate;
#[cfg(target_os = "linux")]
mod uistatecli;
#[cfg(target_os = "linux")]
mod uistore;
#[cfg(target_os = "linux")]
mod unlock;
#[cfg(target_os = "linux")]
mod update;
#[cfg(target_os = "linux")]
mod usage;
#[cfg(target_os = "linux")]
mod userfile;
#[cfg(target_os = "linux")]
mod vulkan;

#[cfg(target_os = "linux")]
use crate::backend::proto::error_line;
#[cfg(target_os = "linux")]
use claims::{claim_picker, default_command, icons, release_both};
#[cfg(target_os = "linux")]
use std::io::{IsTerminal, Write as _};
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::process::exit;
#[cfg(target_os = "linux")]
pub(crate) use usage::usage;

// A reveal names a file; the window opens on its parent with that entry selected.
#[cfg(target_os = "linux")]
fn select_target(raw: &str) -> Option<(PathBuf, PathBuf)> {
    let path = if let Some(rest) = raw.strip_prefix("file://") {
        paths::uri_path(rest)
    } else {
        flea::bytename::exact(raw)
    };
    let parent = path.parent()?.to_path_buf();
    Some((parent, path))
}

// Only a flash picker invocation takes the verb: a bare flash is a path like any other, so a folder named flash still opens.
#[cfg(target_os = "linux")]
pub(crate) fn flash_picker(args: &[String]) -> bool {
    args.get(1).map(String::as_str) == Some("flash")
        && args.get(2).map(String::as_str) == Some("choose")
}

// Sample input: ["flea", "--gui", "--version"] is stray; ["flea", "--tui", "--", "--version"] and ["flea", "--open", "--version"] name a path.
#[cfg(target_os = "linux")]
fn stray_version(args: &[String]) -> bool {
    !matches!(args.get(1).map(String::as_str), Some("--open" | "--terminal"))
        && args.iter().take_while(|a| *a != "--").any(|a| a == "--version")
}
// One window's backend over stdin and stdout.
#[cfg(target_os = "linux")]
pub(crate) fn serve_backend() -> ! {
    let code = backend::run::run();
    backend::pluginruntime::shutdown();
    backend::run::let_go_of_client();
    exit(code)
}
#[cfg(target_os = "linux")]
#[cfg(test)]
mod copysrc_tests;

#[cfg(target_os = "linux")]
fn main() {
    // args() panics on a non-UTF-8 argument and a Linux filename is any bytes, so each argument is carried as its exact text.
    let args: Vec<String> = std::env::args_os()
        .map(|a| flea::bytename::path_text(std::path::Path::new(&a)).into_owned())
        .collect();
    if args
        .first()
        .is_some_and(|program| flea::taildrop_send::is_gui_sender(program))
    {
        exit(shelfops::send(&args[1..]));
    }

    // These entry points own their arguments before global flag or display parsing.
    match args.get(1).map(String::as_str) {
        Some("--plugin-host") => exit(backend::pluginhost::run()),
        Some("ipc") => exit(flea::ipc::client::run(&args[2..])),
        Some("mcp") => exit(flea::mcp::run(&args[2..])),
        _ => {}
    }

    // flea --action <id> and flea --actions: one request to a running window's IPC socket, never a new window.
    if matches!(
        args.get(1).map(String::as_str),
        Some("--action" | "--actions")
    ) {
        exit(flea::ipc::action::run(&args[1..]));
    }

    if args.len() == 2 && matches!(args[1].as_str(), "--version" | "-V") {
        println!("{}", flea::build_info::version());
        exit(0);
    }
    // Beside another flag it is refused rather than winning over it; after `--`, or as the path a verb opens, it is a name.
    if stray_version(&args) {
        usage("--version takes nothing");
    }
    if let Some(code) = update::run(&args[1..]) {
        exit(code);
    }

    if args.get(1).map(String::as_str) == Some("--backend") {
        serve_backend();
    }

    if args.get(1).map(String::as_str) == Some("--preview-raster") {
        exit(backend::previewraster::run(&args[2..]));
    }

    if args.get(1).map(String::as_str) == Some("--3d-thumbnail-worker") {
        exit(backend::thumbs::model::worker(&args[2..]));
    }

    // flea --thumb-worker and --image-thumb-worker: backend-started thumbnail workers on stdin.
    if let Some(code) = backend::imgthumb::dispatch(&args) {
        exit(code);
    }

    // flea --figure-helper, --figure-compile and --figure-store: the figure engine's launcher modes; see AGENTS.md "Markdown figures".
    if let Some(code) = figurehelper::dispatch(&args) {
        exit(code);
    }

    // flea --launch-warm <list> <gvfs-path> <gvfs-dest>: one fork for both launch jobs, "-" skips one.
    if args.len() == 5 && args[1] == "--launch-warm" {
        exit(gui::run_launch_warm(&args[2], &args[3], &args[4]));
    }
    if args.get(1).map(String::as_str) == Some("--launch-warm") {
        usage("--launch-warm takes a list, a gvfs path and a destination");
    }

    // flea --prewarm <path> <count> <dest>
    if args.len() == 5 && args[1] == "--prewarm" {
        let first: usize = args[3].parse().unwrap_or(0);
        match launcher::prewarm::write_prewarm(&args[2], first, &flea::bytename::exact(&args[4])) {
            Ok(()) => exit(0),
            Err(e) => {
                eprintln!("{}", error_line(&e));
                exit(1);
            }
        }
    }
    if args.get(1).map(String::as_str) == Some("--prewarm") {
        usage("--prewarm takes a path, a first index and a destination");
    }

    // flea --open <path> [images...]: the window's entrance; the first target still asks the run card.
    if args.len() >= 3 && args[1] == "--open" {
        exit(open::open_many(&args[2..]));
    }
    if args.get(1).map(String::as_str) == Some("--open") {
        usage("--open <path> [images...]");
    }

    // flea --terminal <dir>
    if args.len() == 3 && args[1] == "--terminal" {
        exit(terminal::open_terminal(&args[2]));
    }
    if args.get(1).map(String::as_str) == Some("--terminal") {
        usage("--terminal takes one directory");
    }

    // flea --terminal-ssh <user@host>: the Tailnet row's Open Terminal.
    if args.len() == 3 && args[1] == "--terminal-ssh" {
        exit(terminal::open_ssh(&args[2]));
    }
    if args.get(1).map(String::as_str) == Some("--terminal-ssh") {
        usage("--terminal-ssh takes one host");
    }

    // flea --unlock <device>: the encrypted-drive dialog, see src/unlock.rs.
    if let Some(code) = unlock::dispatch(&args) {
        exit(code);
    }

    // flea --run, --run-terminal, --open-text and --open-handler: the run card's own launches; see src/runfile.rs.
    if let Some(code) = runfile::dispatch(&args) {
        exit(code);
    }

    // flea --default [off] [--no-udiskie] and --udiskie [off]: the per-user steps pacman cannot own.
    if matches!(args.get(1).map(String::as_str), Some("--default" | "--udiskie")) {
        exit(default_command(&args));
    }

    // corner: an undocumented alias for --default off, kept out of usage on purpose.
    if args.len() == 2 && args[1] == "--youleftmeforstrata" {
        exit(release_both());
    }
    if args.get(1).map(String::as_str) == Some("--youleftmeforstrata") {
        usage("--youleftmeforstrata takes nothing");
    }

    // flea --icons [sync|off]: the Omarchy dock and titlebar icons alone, see docs/install.md.
    if args.get(1).map(String::as_str) == Some("--icons") {
        exit(icons(&args[2..]));
    }

    // flea --picker [off]: the chooser routing, the other per-user step, see docs/install.md.
    if args.len() == 2 && args[1] == "--picker" {
        exit(claim_picker());
    }
    if args.len() == 3 && args[1] == "--picker" && args[2] == "off" {
        exit(chooser::release());
    }
    if args.get(1).map(String::as_str) == Some("--picker") {
        usage("--picker takes nothing, or off");
    }

    // flea --pick <reply>: one portal request's picker window, opened by tools/flea-portal.
    if args.len() == 3 && args[1] == "--pick" {
        exit(gui::pick(&args[2]));
    }
    if args.get(1).map(String::as_str) == Some("--pick") {
        usage("--pick takes one reply file");
    }

    // flea --clip-own: the detached owner behind one clipboard copy, reading its payload on stdin.
    if args.len() == 2 && args[1] == "--clip-own" {
        exit(clip::own::run());
    }
    if args.get(1).map(String::as_str) == Some("--clip-own") {
        usage("--clip-own takes nothing");
    }

    // flea --clip get|set copy|cut|clear TOKEN: the terminal and test seam over the clipboard.
    if args.len() == 3 && args[1] == "--clip" && args[2] == "get" {
        exit(clip::cli::get());
    }
    if args.len() == 4
        && args[1] == "--clip"
        && args[2] == "set"
        && (args[3] == "copy" || args[3] == "cut")
    {
        exit(clip::cli::set(&args[3]));
    }
    if args.len() == 4 && args[1] == "--clip" && args[2] == "clear" {
        exit(clip::cli::clear(&args[3]));
    }
    if args.get(1).map(String::as_str) == Some("--clip") {
        usage("--clip takes get, set copy|cut, or clear TOKEN");
    }

    // flea --ui-state [<json patch>]: the shared ui.json read and update path, see AGENTS.md "The state file".
    if args.get(1).map(String::as_str) == Some("--ui-state") {
        exit(uistatecli::ui_state(&args));
    }

    // Verbs that parse their own arguments: shelf <verb> serves the shelf plugin, flash choose [start] the flasher's picker.
    match args.get(1).map(String::as_str) {
        Some("--favourites") => exit(favourites::command(&args)),
        Some("shelf") => exit(shelfcli::command(&args)),
        Some("plugin") if plugincli::is_command(&args) => exit(plugincli::command(&args)),
        Some("flash") if flash_picker(&args) => exit(shelfplaces::flash_command(&args)),
        _ => {}
    }
    let launchargs::Options {
        want_tui,
        print_target,
        tui_options,
        select_raw,
        start,
        help,
    } = launchargs::Options::parse(&args).unwrap_or_else(|error| usage(&error));
    if help {
        usage::help();
    }
    let start = start.map(|s| paths::commandline_path(&s));
    let select_raw = select_raw.map(|s| paths::commandline_path(&s));

    // Test-only: prints the resolved (parent, target) pair and exits, so a reveal is testable without a window.
    if print_target {
        match select_raw.as_deref().and_then(select_target) {
            Some((parent, target)) => {
                let line = [parent.as_os_str(), target.as_os_str()].map(OsStrExt::as_bytes).join(&b' ');
                exit(i32::from(std::io::stdout().write_all(&[&line[..], b"\n"].concat()).is_err()));
            }
            None => usage("--print-target needs --select <uri|path> naming a target with a parent"),
        }
    }

    // A reveal opens the target's directory; a missing target still opens it, with nothing selected.
    let (open_path, select_path) = match select_raw.as_deref().and_then(select_target) {
        Some((parent, target)) => (
            Some(flea::bytename::path_text(&parent).into_owned()),
            Some(flea::bytename::path_text(&target).into_owned()),
        ),
        None => (start, None),
    };

    // Explicit terminal mode never writes escape codes into a pipeline.
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if want_tui {
        if !interactive {
            eprintln!("flea: the terminal interface needs a terminal on stdin and stdout");
            exit(2);
        }
        if dumb_terminal(std::env::var_os("TERM").as_deref()) {
            eprintln!("flea: the terminal interface cannot draw on a dumb terminal (TERM=dumb)");
            exit(2);
        }
        exit(tui::run(
            open_path.as_deref(),
            select_path.as_deref(),
            &tui_options,
        ));
    }

    if gui::reject_legacy_frontend() {
        exit(2);
    }
    if !paths::has_display() {
        eprintln!("flea: there is no graphical session to open a window in");
        exit(2);
    }

    exit(gui::exec_gpui(open_path.as_deref(), select_path.as_deref()));
}

// TERM=dumb names a terminal that cannot move its cursor, so a drawn interface would only print escape codes.
#[cfg(target_os = "linux")]
fn dumb_terminal(term: Option<&std::ffi::OsStr>) -> bool {
    term.is_some_and(|term| term == "dumb")
}

#[cfg(target_os = "linux")]
#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
