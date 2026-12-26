//! SMB passwords in the system keyring: GVfs reads one before it asks, and Flea saves one only when the card's box is ticked.
use super::{
    mount::{Effect, Mounts, Phase, Request},
    service::{Service, ServiceEvent},
};
use crate::g2::device_rail::{
    process::{Event, Job},
    secret::Secret,
};
use flea::ui_logic_network_shares::{self as logic, form::Form};
use gpui::Context;

// Long enough to answer the desktop's own prompt for a locked keyring; the share is already opening meanwhile.
const STORE_LIMIT: u64 = 60;

pub(super) fn smb(uri: &str) -> bool {
    logic::protocols::scheme_of(uri) == "smb"
}

/// A named SMB login with no password here: only the keyring can answer for it without asking.
pub(super) fn may_answer(request: &Request) -> bool {
    smb(&request.uri)
        && logic::credentialed(&request.uri)
        && !request.authenticated
        && request.password.is_empty()
}

/// `gio mount` has no way to save a password, so this writes the item GVfs looks up: its schema, user, server, protocol,
/// and the domain and port only when the address names them. The password goes to stdin alone.
fn store_job(request: &Request) -> Option<Job> {
    if !request.remember || !smb(&request.uri) || request.password.is_empty() {
        return None;
    }
    let address = Form::saved_address(&request.uri).ok()?;
    if address.user.is_empty() {
        return None;
    }
    let mut argv: Vec<String> = ["timeout", "--", &STORE_LIMIT.to_string(), "secret-tool"]
        .map(String::from)
        .into();
    argv.push("store".into());
    argv.push(format!("--label={}@{}", address.user, address.host));
    argv.push("--".into());
    let mut attribute = |name: &str, value: String| argv.extend([name.to_string(), value]);
    attribute("xdg:schema", "org.gnome.keyring.NetworkPassword".into());
    attribute("protocol", "smb".into());
    attribute("server", address.host);
    attribute("user", address.user);
    if !address.domain.is_empty() {
        attribute("domain", address.domain);
    }
    if address.port != 445 {
        attribute("port", address.port.to_string());
    }
    Some(Job {
        argv,
        // GLib decodes the label by the locale and refuses a name that is not ASCII under plain C.
        env: vec![("LC_ALL".into(), "C.UTF-8".into())],
        stdin: Some(Secret::from_bytes(request.password.expose())),
        ..Job::default()
    })
}

/// A request that opens with `remember` still set had its password dropped unsaved, so the pane is told.
pub(super) fn not_remembered(request: &Request) -> Option<Effect> {
    request.remember.then_some(Effect::NotRemembered {
        origin: request.origin,
    })
}

impl Mounts {
    pub(super) fn opens_smb(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| smb(&f.request.uri))
    }

    /// Only a password the server has just taken is saved.
    pub(super) fn store_password(&mut self) -> Option<Effect> {
        let request = &mut self.flight.as_mut()?.request;
        let job = store_job(request);
        request.remember = false;
        Some(Effect::Store {
            job: job?,
            origin: request.origin,
        })
    }

    /// An SMB mount that failed may already be mounted, or have been answered by the keyring, and gio's exit code says
    /// neither. gio info decides, and `reason` is what the card hears if nothing is mounted. No server took the password,
    /// so it is never saved: after exit 1 the keyring already holds one that works, after exit 2 it may hold none.
    pub(super) fn verify(&mut self, reason: &'static str, code: i32, now: u64) -> Vec<Effect> {
        if let Some(f) = &mut self.flight {
            f.failed = true;
            f.unproven = Some(reason);
            f.request.password.clear();
            f.request.remember &= code == 2;
        }
        self.run(Phase::Info, now)
    }
}

impl Service {
    pub(super) fn store(&mut self, job: Job, origin: u64, cx: &mut Context<Self>) {
        // The slot holds one job, so a save still waiting ends here, where shutdown could no longer reach it.
        self.store.kill();
        let handle = self.runner.start(job);
        let events = handle.events.clone();
        let run = self.store.start(handle);
        let epoch = self.store_epoch;
        self.readers.retain(|task| !task.is_ready());
        self.readers.push(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if let Event::Exited(out) = event {
                    let _ = this.update(cx, |this, cx| {
                        let _ = this.store.ended(run);
                        // Every save from before shutdown reports a non-zero exit, even if a newer save ended first.
                        if this.store_epoch == epoch && out.code != 0 {
                            cx.emit(ServiceEvent(Effect::NotRemembered { origin }));
                        }
                    });
                    break;
                }
            }
        }));
    }
}
