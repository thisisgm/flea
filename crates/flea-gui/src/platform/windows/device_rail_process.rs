//! Non-Unix child runner for `device_rail::process`.
use crate::g2::device_rail::process::{Control, Event, Job, Outcome, MISSING};
use async_channel::Sender;
use std::io;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

pub(crate) fn run(job: Job, control: &Control, send: &Sender<Event>) {
    let Some((program, args)) = job.argv.split_first() else {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    };
    if control.kill.load(Ordering::SeqCst) {
        let _ = send.send_blocking(Event::Exited(Outcome::code(-1)));
        return;
    }
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .args(args)
        .args(&job.native_args)
        .envs(job.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match command.output() {
        Ok(out) => {
            let _ = send.send_blocking(Event::Started);
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: out.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            }));
        }
        Err(error) => {
            let missing = error.kind() == io::ErrorKind::NotFound;
            let _ = send.send_blocking(Event::Exited(Outcome {
                code: if missing { MISSING } else { -1 },
                stdout: String::new(),
                stderr: error.to_string(),
            }));
        }
    }
}
