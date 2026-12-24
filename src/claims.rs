use crate::defaults::{self, omarchyicons, REFUSED};
use crate::{chooser, usage};
use flea::udiskierule;

// --default owns both per-user steps, because a user updating from 0.1.3 has no picker routing yet.
pub(super) fn default_command(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("--default") => default_flag(&args[2..]),
        Some("--udiskie") => udiskie_flag(&args[2..]),
        _ => usage("unknown default command"),
    }
}

fn default_flag(rest: &[String]) -> i32 {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => claim_both(true),
        ["off"] => release_both(),
        ["--no-udiskie"] => claim_both(false),
        ["off", "--no-udiskie"] => release_both_without_udiskie(),
        _ => usage("--default takes nothing, off, or --no-udiskie"),
    }
}

fn udiskie_flag(rest: &[String]) -> i32 {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] => udiskierule::claim(),
        ["off"] => udiskierule::release(),
        _ => usage("--udiskie takes nothing, or off"),
    };
    report(done)
}

fn report(done: Result<String, String>) -> i32 {
    match done {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(error) => {
            eprintln!("flea: {error}");
            REFUSED
        }
    }
}

pub(super) fn claim_both(udiskie: bool) -> i32 {
    let handler = if udiskie {
        defaults::claim()
    } else {
        defaults::claim_without_udiskie()
    };
    // A refused handler claim has claimed nothing, so the picker half must not write either.
    if handler != 0 {
        return handler;
    }
    let (command, undo) = if udiskie {
        ("flea --default", "flea --default off")
    } else {
        ("flea --default --no-udiskie", "flea --default off --no-udiskie")
    };
    // A source build has no flea.portal to prefer, which is the picker's precondition, not a failure here.
    let status = if chooser::backend_installed() {
        chooser::claim(command)
    } else {
        eprintln!(
            "flea: no file chooser service is installed, so Flea could not become the file chooser"
        );
        0
    };
    // The one undo line this invocation ends on: --default off releases both halves it just claimed.
    println!("undo both with: {undo}");
    status
}

// flea --picker on its own, so it owns the undo line --default must not print for it.
pub(super) fn claim_picker() -> i32 {
    let installed = chooser::backend_installed();
    let status = chooser::claim("flea --picker");
    if installed {
        println!("undo both with: flea --picker off");
    }
    status
}

pub(super) fn release_both() -> i32 {
    let handler = defaults::release();
    let picker = chooser::release();
    handler.max(picker)
}

fn release_both_without_udiskie() -> i32 {
    let handler = defaults::release_without_udiskie();
    let picker = chooser::release();
    handler.max(picker)
}

// flea --icons [sync|off]: the Omarchy icon templates alone; sync is the quiet run a window starts after its first frame.
pub(super) fn icons(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] => omarchyicons::claim(),
        ["sync"] => omarchyicons::sync(),
        ["off"] => omarchyicons::release(),
        _ => usage("--icons takes nothing, sync, or off"),
    };
    report(done)
}
