//! Windows app-launch helper (no systemd scopes on Windows).
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

pub fn command(program: impl AsRef<OsStr>, label: &str) -> Command {
    command_with_args(program, label, std::iter::empty::<&OsStr>())
}

pub fn command_with_args<I>(program: impl AsRef<OsStr>, label: &str, args: I) -> Command
where
    I: IntoIterator + Clone,
    I::Item: AsRef<OsStr>,
{
    command_with_args_in_path(program, label, args, std::env::var_os("PATH").as_deref())
}

pub fn command_with_args_in_path<I>(
    program: impl AsRef<OsStr>,
    label: &str,
    args: I,
    path: Option<&OsStr>,
) -> Command
where
    I: IntoIterator + Clone,
    I::Item: AsRef<OsStr>,
{
    Batch::default().command_with_args_in_path(program, label, args, path)
}

#[derive(Default)]
pub struct Batch;

impl Batch {
    pub fn command_with_args<I>(&mut self, program: impl AsRef<OsStr>, label: &str, args: I) -> Command
    where
        I: IntoIterator + Clone,
        I::Item: AsRef<OsStr>,
    {
        self.command_with_args_in_path(program, label, args, std::env::var_os("PATH").as_deref())
    }

    pub fn command_with_args_in_path<I>(
        &mut self,
        program: impl AsRef<OsStr>,
        _label: &str,
        args: I,
        _path: Option<&OsStr>,
    ) -> Command
    where
        I: IntoIterator + Clone,
        I::Item: AsRef<OsStr>,
    {
        let mut child = Command::new(program.as_ref());
        child.args(args);
        child
    }
}

pub fn label_from_path(path: &Path) -> Cow<'_, str> {
    path.file_name()
        .map_or(Cow::Borrowed("app"), OsStr::to_string_lossy)
}
