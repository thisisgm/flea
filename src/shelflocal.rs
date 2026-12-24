// The shelf's LocalSend verbs: availability matches Flea's own localsend-cli detection, the peer
// list is LocalSend's own discovery, and a send is the same headless CLI the window drives.
use crate::backend::localsend;
use crate::shelfops::Cancellable;
use std::sync::atomic::Ordering;

pub fn available() -> i32 {
    match localsend::shelf::available() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("flea: {}", error);
            2
        }
    }
}

// One line per device, its address, a tab, then the name a person knows it by.
pub fn peers() -> i32 {
    match localsend::shelf::peers() {
        Ok(devices) => {
            for (address, name) in devices {
                println!("{}\t{}", address, name);
            }
            0
        }
        Err(error) => {
            eprintln!("flea: {}", error);
            2
        }
    }
}

// The card draws the run off these lines, and `flea shelf cancel` stops it as it stops a transfer.
pub fn send(rest: &[String]) -> i32 {
    let started = parse_send(rest).and_then(|asked| Ok((asked, Cancellable::begin()?)));
    let ((address, name, paths), run) = match started {
        Ok(started) => started,
        Err(error) => {
            eprintln!("flea: {}", error);
            return 2;
        }
    };
    println!(r#"{{"t":"sendstarted","n":{}}}"#, paths.len());
    let sent = localsend::shelf::send(name, address, paths, &run.flag);
    match sent {
        Ok(()) => 0,
        Err(error) => {
            if run.flag.load(Ordering::Relaxed) {
                println!(r#"{{"t":"sendcancelled"}}"#);
            }
            eprintln!("flea: {}", error);
            2
        }
    }
}

// Sample input: ["192.0.2.7", "Twin", "/d/one.txt"], the device's address, its name, then the files.
fn parse_send(rest: &[String]) -> Result<(&str, &str, &[String]), String> {
    match rest {
        [address, name, paths @ ..] if !address.is_empty() && !name.is_empty() && !paths.is_empty() => {
            Ok((address, name, paths))
        }
        _ => Err("shelf localsend-send takes an address, a name, then the paths".to_string()),
    }
}

#[cfg(test)]
#[path = "shelflocal_tests.rs"]
mod tests;
