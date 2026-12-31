// Deadline-bounded udiskie restart helper invocation and process-list poll.
use super::{
    another_udiskie, on_path, Running, PROGRAM, RESTART_POLL, RESTART_WAIT, RESTART_YOURSELF,
};
use crate::child_output::capture_output;
use crate::error::io_message;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Instant;

const CMDLINE_DISPLAY_MAX: usize = 1024;

// Bounds only human-readable manual restart display; live helper exec passes running.args verbatim.
pub(super) fn display_command_line(running: &Running) -> String {
    let mut out = String::from(PROGRAM);
    let mut truncated = false;
    for arg in &running.args {
        if out.len() + 1 + arg.len() > CMDLINE_DISPLAY_MAX {
            let take = CMDLINE_DISPLAY_MAX.saturating_sub(out.len() + 4);
            if take > 0 {
                out.push(' ');
                let mut end = take.min(arg.len());
                while !arg.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&arg[..end]);
            }
            truncated = true;
            break;
        }
        out.push(' ');
        out.push_str(arg);
    }
    if truncated {
        while out.len() + 3 > CMDLINE_DISPLAY_MAX {
            out.pop();
        }
        out.push_str("...");
    }
    out
}

#[cfg(test)]
pub(super) fn restart(
    running: &[Running],
    helper: &str,
    processes: impl Fn() -> Vec<Running>,
) -> Result<String, String> {
    restart_before(running, helper, processes, Instant::now() + RESTART_WAIT)
}

// udiskie reads its config once, at startup, so a running one is started again with its own arguments.
// The helper and the process list are passed in, so a test never sees the udiskie its user runs.
pub(super) fn restart_before(
    running: &[Running],
    helper: &str,
    processes: impl Fn() -> Vec<Running>,
    deadline: Instant,
) -> Result<String, String> {
    let Some(first) = running.first() else {
        return Ok(String::new());
    };
    let before: Vec<u32> = running.iter().map(|r| r.pid).collect();
    if another_udiskie(&before, &processes()) || !on_path(helper) {
        return Ok(format!(
            ". udiskie reads its config when it starts, {}{}",
            RESTART_YOURSELF,
            display_command_line(first)
        ));
    }
    if Instant::now() >= deadline {
        return Ok(format!(
            ". {} timed out before starting. udiskie reads its config when it starts, {}{}",
            helper,
            RESTART_YOURSELF,
            display_command_line(first)
        ));
    }
    let wait_deadline = deadline.min(Instant::now() + RESTART_WAIT);
    // spawn() fails only before the helper runs, so nothing was stopped.
    let child = match Command::new(helper)
        .arg(PROGRAM)
        .args(&first.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            return Ok(format!(
                ". {} could not be started ({}). udiskie reads its config when it starts, {}{}",
                helper,
                io_message(&e),
                RESTART_YOURSELF,
                display_command_line(first)
            ));
        }
    };
    if let Err(e) = capture_output(child, wait_deadline, [0, 0]) {
        return Err(if e.kind() == ErrorKind::TimedOut {
            format!(". {} timed out, so start it again: {}", helper, display_command_line(first))
        } else {
            format!(
                ". {} could not finish ({}), so start it again: {}",
                helper,
                io_message(&e),
                display_command_line(first)
            )
        });
    }
    let dir = first.config.clone();
    loop {
        if processes()
            .iter()
            .any(|r| r.config == dir && !before.contains(&r.pid))
        {
            return Ok(", and udiskie restarted".to_string());
        }
        let left = wait_deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(RESTART_POLL));
    }
    Err(format!(
        ". udiskie did not come back from {}, so start it again: {}",
        helper,
        display_command_line(first)
    ))
}
