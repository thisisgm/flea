//! How one tagger asks Hyprland: over its control socket, or through a bounded hyprctl.
use super::super::{dispatch_ran, lua_tag, socket, TAG};
use super::{warn_once, Tagger, HYPRCTL_MAX_BYTES};
use std::io;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

// The control socket answers in well under a millisecond, so a slower one is a stalled compositor.
const SOCKET_TIMEOUT: Duration = Duration::from_millis(500);

impl Tagger {
    // None when no control socket serves this tagger, so hyprctl runs; a compositor that stalls answers once, never twice.
    fn socket_request(&self, args: &[&str]) -> Option<io::Result<String>> {
        let socket = self.control.as_deref()?;
        match socket::request(socket, args, self.timeout.min(SOCKET_TIMEOUT))? {
            Err(error) if !socket::stalled(&error) => None,
            answer => Some(answer),
        }
    }

    fn run_hyprctl(&self, args: &[&str]) -> io::Result<Output> {
        let mut cmd = Command::new(&self.hyprctl);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);
        let child = cmd.spawn()?;
        flea::child_output::capture_output(
            child,
            Instant::now() + self.timeout,
            [HYPRCTL_MAX_BYTES, 0],
        )
    }

    /// Runs hyprctl for its stdout; a failure logs once and reads as no answer.
    pub(super) fn query(&self, args: &[&str]) -> Option<String> {
        if let Some(answer) = self.socket_request(args) {
            return answer
                .inspect_err(|error| {
                    warn_once(&format!("{} got no answer: {error}", args.join(" ")))
                })
                .ok();
        }
        match self.run_hyprctl(args) {
            Ok(Output { status, stdout, .. }) if status.success() => {
                Some(String::from_utf8_lossy(&stdout).into_owned())
            }
            Ok(output) => {
                warn_once(&format!(
                    "hyprctl {} exited with {}",
                    args.join(" "),
                    output.status
                ));
                None
            }
            Err(error) => {
                warn_once(&format!("hyprctl {} did not run: {error}", args.join(" ")));
                None
            }
        }
    }

    /// Adds or removes Flea's tag, trying the Lua dispatcher first and the classic tagwindow form after; true when one ran.
    pub(super) fn dispatch(&self, address: &str, add: bool) -> bool {
        let tag = format!("{}{TAG}", if add { '+' } else { '-' });
        let window = format!("address:{address}");
        let lua = lua_tag(&window, &tag);
        // The Lua form is refused on Hyprland builds that only know tagwindow, so only a second refusal warns.
        if self.dispatched(&["dispatch", lua.as_str()]).is_ok() {
            return true;
        }
        let classic = ["dispatch", "tagwindow", tag.as_str(), window.as_str()];
        match self.dispatched(&classic) {
            Ok(()) => true,
            Err(reply) => {
                warn_once(&format!("hyprctl did not tag {window} {tag}: {reply}"));
                false
            }
        }
    }

    // The reply decides, never the exit status: hyprctl exits 0 when a dispatcher refuses.
    pub(super) fn dispatched(&self, args: &[&str]) -> Result<(), String> {
        let reply = match self.socket_request(args) {
            Some(answer) => answer.map_err(|error| error.to_string())?,
            None => {
                let output = self.run_hyprctl(args).map_err(|error| error.to_string())?;
                String::from_utf8_lossy(&output.stdout).into_owned()
            }
        };
        if dispatch_ran(&reply) {
            Ok(())
        } else {
            Err(reply.trim().to_owned())
        }
    }
}

// Sample input: "usage: hyprctl [flags] <command>" or "unknown request".
pub(super) fn eval_unavailable(reply: &str) -> bool {
    reply.starts_with("usage: hyprctl ")
        || matches!(
            reply,
            "unknown request" | "unknown command" | "unknown command: eval"
        )
}
