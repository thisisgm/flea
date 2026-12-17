//! Cloud mode has a distinct input surface. Cached rows must never target the
//! active local pane's rename, delete, drag, preview or paste operations.
use crate::state::Shell;
use flea::{
    json::escape,
    jsondoc::{parse, Json},
};
use gpui::{Context, KeyDownEvent, Window};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
};
mod keys;
mod view;

fn text<'a>(v: &'a Json, key: &str) -> &'a str {
    v.get(key).and_then(Json::as_str).unwrap_or("")
}
fn num(v: &Json, key: &str) -> usize {
    v.get(key).and_then(Json::as_f64).unwrap_or_default() as usize
}
fn flag(v: &Json, key: &str) -> bool {
    v.get(key).and_then(Json::as_bool) == Some(true)
}
fn array<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    v.get(key).and_then(Json::as_array).unwrap_or_default()
}
fn split(root: &Path, path: &str) -> Option<(String, String)> {
    let relative = Path::new(path).strip_prefix(root).ok()?;
    let mut parts = relative.components();
    let drive = parts.next()?.as_os_str().to_str()?;
    if !matches!(drive, "Apple" | "Google")
        || parts
            .clone()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some((drive.into(), parts.as_path().to_str()?.into()))
}

pub(crate) struct Browser {
    pub visible: bool,
    scroll: gpui::ScrollHandle,
    tx: mpsc::Sender<String>,
    gen: usize,
    drive: String,
    path: String,
    query: String,
    order: String,
    page: usize,
    hidden: bool,
    selected: String,
    activity: bool,
    data: Json,
    failed: bool,
    confirm: String,
    search: bool,
    history: Vec<(String, String)>,
}

impl Browser {
    fn start(cx: &mut Context<Shell>) -> Self {
        let (tx, rx) = mpsc::channel::<String>();
        let (send, recv) = async_channel::bounded(8);
        let program = std::env::var_os("FLEA_CLOUD_WORKER").unwrap_or_default();
        std::thread::spawn(move || {
            let Ok(mut child) = Command::new(program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
            else {
                return;
            };
            let mut input = child.stdin.take().unwrap();
            let output = child.stdout.take().unwrap();
            std::thread::spawn(move || {
                for line in rx {
                    if writeln!(input, "{line}").is_err() {
                        break;
                    }
                }
            });
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(value) = parse(&line) {
                    if send.send_blocking(value).is_err() {
                        break;
                    }
                }
            }
            let _ = child.wait();
        });
        cx.spawn(async move |this, cx| {
            while let Ok(value) = recv.recv().await {
                if this
                    .update(cx, |shell, cx| {
                        if let Some(b) = shell.cloud.as_mut() {
                            if b.gen == num(&value, "gen") {
                                b.data = value;
                                if b.visible {
                                    cx.notify()
                                }
                            }
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |shell, cx| {
                if let Some(b) = shell.cloud.as_mut() {
                    b.failed = true;
                    cx.notify()
                }
            });
        })
        .detach();
        Self {
            visible: true,
            scroll: gpui::ScrollHandle::new(),
            tx,
            gen: 0,
            drive: String::new(),
            path: String::new(),
            query: String::new(),
            order: "Name".into(),
            page: 0,
            hidden: false,
            selected: String::new(),
            activity: false,
            data: Json::Null,
            failed: false,
            confirm: String::new(),
            search: false,
            history: vec![],
        }
    }

    fn send(&mut self, op: &str, target: &str) {
        if op == "View" {
            self.scroll = gpui::ScrollHandle::new();
        }
        self.gen += 1;
        let msg = format!(
            r#"[{},"{}","{}","{}","{}",{},{},"{}","{}"]"#,
            self.gen,
            self.drive,
            escape(&self.path),
            escape(&self.query),
            self.order,
            self.page,
            self.hidden,
            escape(op),
            escape(target)
        );
        if self.tx.send(msg).is_err() {
            self.failed = true;
        }
    }
    fn browse(&mut self, drive: String, path: String) {
        if !self.drive.is_empty() && (self.drive != drive || self.path != path) {
            self.history.push((self.drive.clone(), self.path.clone()));
        }
        self.drive = drive;
        self.path = path;
        self.visible = true;
        self.confirm.clear();
        self.scroll = gpui::ScrollHandle::new();
        self.search = false;
        self.query.clear();
        self.activity = false;
        self.page = 0;
        self.selected.clear();
        self.data = Json::Null;
        self.send("Browse", "");
    }
    fn rows(&self) -> &[Json] {
        array(&self.data, "rows")
    }
    fn act(&mut self, op: &str, target: &str) {
        if matches!(op, "Remove" | "Clear" | "Publish") && self.confirm != op {
            self.confirm = op.to_owned();
            return;
        }
        self.confirm.clear();
        if op != "Search" {
            self.search = false
        }
        match op {
            "Dismiss" => (),
            "Close" => self.visible = false,
            "Activity" => self.activity = !self.activity,
            "Search" => self.search = true,
            "Reset" => {
                self.query.clear();
                self.page = 0;
                self.search = false;
                self.send("View", "")
            }
            "Select" => {
                self.selected = target.into();
                if self
                    .rows()
                    .iter()
                    .any(|v| text(v, "path") == target && flag(v, "folder"))
                {
                    self.send("Preview", target)
                } else {
                    self.send("Select", target)
                }
            }
            "Folder" => self.browse(self.drive.clone(), target.into()),
            "Drive" => self.browse(target.into(), String::new()),
            "Back" => {
                if let Some((drive, path)) = self.history.pop() {
                    self.drive.clear();
                    self.browse(drive, path)
                } else {
                    self.visible = false
                }
            }
            "Up" => {
                if self.path.is_empty() {
                    self.visible = false
                } else {
                    self.browse(
                        self.drive.clone(),
                        self.path.rsplit_once('/').map_or("", |x| x.0).into(),
                    )
                }
            }
            "Next" | "Previous" | "Hidden" | "Sort" => {
                self.page = match op {
                    "Next" => self.page + 1,
                    "Previous" => self.page.saturating_sub(1),
                    _ => 0,
                };
                if op == "Hidden" {
                    self.hidden = !self.hidden
                }
                if op == "Sort" {
                    self.order = match &*self.order {
                        "Name" => "Recent",
                        "Recent" => "Size",
                        _ => "Name",
                    }
                    .into()
                }
                self.selected.clear();
                self.send("View", "")
            }
            _ => self.send(op, target),
        }
    }
}

impl Shell {
    pub(crate) fn cloud_open(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(root) = std::env::var_os("FLEA_CLOUD_ROOT") else {
            return false;
        };
        let Some((drive, rel)) = split(Path::new(&root), path) else {
            return false;
        };
        if std::env::var_os("FLEA_CLOUD_WORKER").is_none() {
            return false;
        }
        let browser = self.cloud.get_or_insert_with(|| Browser::start(cx));
        browser.browse(drive, rel);
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn cloud_step(
        &mut self,
        side: usize,
        step: &super::navigate::Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use super::navigate::Step;
        if self.cloud.as_ref().is_some_and(|b| b.visible)
            || std::env::var_os("FLEA_CLOUD_ROOT").is_none()
        {
            return false;
        }
        match step {
            Step::OpenPlace(path) | Step::Open(path) => self.cloud_open(path, window, cx),
            Step::OpenCursor => {
                let Some(host) = self.panes.get(side).and_then(Option::as_ref) else {
                    return false;
                };
                let Some(row) = host.pane.held.row(host.pane.cursor).filter(|v| v.dir) else {
                    return false;
                };
                let path = crate::navigation::history::join(host.pane.path(), &row.name);
                self.cloud_open(&path, window, cx)
            }
            _ => false,
        }
    }

    fn show_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.cloud.as_ref() else { return };
        if text(&b.data, "status") != "Connected" {
            return;
        }
        let Some(root) = std::env::var_os("FLEA_CLOUD_ROOT") else {
            return;
        };
        let path = Path::new(&root)
            .join(&b.drive)
            .join(&b.path)
            .to_string_lossy()
            .into_owned();
        if self
            .step(
                self.focus_side,
                super::navigate::Step::OpenPlace(path),
                window,
                cx,
            )
            .is_ok()
        {
            if let Some(b) = self.cloud.as_mut() {
                b.visible = false
            }
        }
    }

    pub(crate) fn cloud_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(root) = std::env::var_os("FLEA_CLOUD_ROOT") else {
            return false;
        };
        let current = self.panes[self.focus_side]
            .as_ref()
            .map(|h| h.pane.path())
            .unwrap_or("");
        let start = if split(Path::new(&root), current).is_some() {
            current.to_owned()
        } else {
            Path::new(&root)
                .join("Apple")
                .to_string_lossy()
                .into_owned()
        };
        self.cloud_open(&start, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_managed_roots() {
        let root = Path::new("/x/Cloud");
        assert_eq!(
            split(root, "/x/Cloud/Apple/a b"),
            Some(("Apple".into(), "a b".into()))
        );
        for path in [
            "/x/Cloud/Apple2",
            "/x/Cloud/Apple/../a",
            "/x/Cloud/reMarkable",
        ] {
            assert!(split(root, path).is_none());
        }
    }
}
