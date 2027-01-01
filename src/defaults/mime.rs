// Coordinated two-MIME default claiming and release over xdg-mime and ~/.config/mimeapps.list.
use super::drop::{drop_default, raw_claims_flea, user_handlers};
use super::rollback::{
    PriorMimeapps, prior_matches_live, published_matches_live, rollback_published,
    snapshot_mimeapps,
};
use super::shadow::{
    OverrideState, check_external_override_before, shadowing_mimeapps_for_before,
    validate_resolver_inputs_before,
};
use super::stage::{publish_claim, stage_claim, validate_prior_keys};
use super::{DESKTOP_ID, EXIT_XDG_MIME, MIME, Refusal};
use crate::claims::{bound_utf8, shown_path};
use crate::userfile::{VersionError, config_home, replace_file_versioned};
use std::borrow::Cow;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// Shared per-operation budget strictly inside Settings' 15 s / 64 KiB outer capture caps so the
// CLI kills its active resolver group, drops staging, rolls back, and prints flea: errors first.
const TOTAL_RESOLVER_BUDGET: Duration = Duration::from_secs(9);
const RELEASE_RESOLVER_BUDGET: Duration = Duration::from_secs(7);
const XDG_MIME_OUTPUT_MAX: usize = 64 * 1024;
const TOTAL_STDERR_FORWARD_MAX: usize = 32 * 1024;
const HANDLER_DISPLAY_MAX: usize = 256;

pub(super) struct ResolverBudget {
    deadline: Instant,
    stderr_remaining: usize,
}

impl ResolverBudget {
    pub(super) fn start_before(op_deadline: Instant, cap: Duration) -> Self {
        Self {
            deadline: (Instant::now() + cap).min(op_deadline),
            stderr_remaining: TOTAL_STDERR_FORWARD_MAX,
        }
    }

    #[cfg(test)]
    pub(super) fn start() -> Self {
        Self::start_before(Instant::now() + TOTAL_RESOLVER_BUDGET, TOTAL_RESOLVER_BUDGET)
    }

    fn forward_stderr(&mut self, bytes: &[u8]) {
        self.forward_stderr_to(bytes, &mut std::io::stderr());
    }

    pub(super) fn forward_stderr_to(&mut self, bytes: &[u8], out: &mut impl std::io::Write) {
        forward_stderr_bounded(bytes, &mut self.stderr_remaining, out);
    }
}

pub(in crate::defaults) fn forward_stderr_bounded(
    bytes: &[u8],
    remaining: &mut usize,
    out: &mut impl std::io::Write,
) {
    if bytes.is_empty() || *remaining == 0 {
        return;
    }
    if bytes.len() <= *remaining && bytes.ends_with(b"\n") {
        let _ = out.write_all(bytes);
        *remaining -= bytes.len();
        return;
    }
    if bytes.len() < *remaining {
        let _ = out.write_all(bytes).and_then(|()| out.write_all(b"\n"));
        *remaining -= bytes.len() + 1;
        return;
    }
    let rem = std::mem::replace(remaining, 0);
    if rem < 2 {
        return;
    }
    let cap = rem - 1;
    let mut cut = cap;
    if (bytes[cap] & 0xC0) == 0x80 {
        let mut lead = cap;
        for _ in 0..3 {
            if lead == 0 || (bytes[lead] & 0xC0) != 0x80 {
                break;
            }
            lead -= 1;
        }
        let expected = match bytes[lead] {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => 0,
        };
        if expected > cap - lead {
            cut = lead;
        }
    }
    if cut == 0 {
        return;
    }
    let slice = &bytes[..cut];
    let _ = out.write_all(slice);
    if !slice.ends_with(b"\n") {
        let _ = out.write_all(b"\n");
    }
}

// Trash scheme handler registered alongside inode/directory so trash:/// URIs open in Flea.
pub(super) const TRASH_MIME: &str = "x-scheme-handler/trash";
pub(super) const CLAIMED_MIMES: [&str; 2] = [MIME, TRASH_MIME];

pub(super) fn claim_mimes_before(op_deadline: Instant) -> Vec<Result<String, Refusal>> {
    let mut budget = ResolverBudget::start_before(op_deadline, TOTAL_RESOLVER_BUDGET);
    let path = match mimeapps_path() {
        Ok(p) => p,
        Err(e) => return vec![Err(e.into())],
    };
    // Snapshot and validate mimeapps.list before either initial query so oversized, dangling, or
    // malformed files refuse upfront and any swap during initial queries is detected.
    let prior = match snapshot_mimeapps(&path) {
        Ok(prior) => prior,
        Err(refusal) => return vec![Err(refusal)],
    };
    if let PriorMimeapps::Present { content, .. } = &prior
        && let Err(refusal) = validate_prior_keys(&path, content)
    {
        return vec![Err(refusal)];
    }
    let mut was = Vec::with_capacity(CLAIMED_MIMES.len());
    for mime in CLAIMED_MIMES {
        match query_default_for(mime, &mut budget) {
            Ok(id) => was.push(id),
            Err(refusal) => return vec![Err(refusal)],
        }
    }
    if was.iter().all(|id| id == DESKTOP_ID) {
        if !prior_matches_live(&path, &prior) {
            return vec![Err(concurrent_edit(&path))];
        }
        return CLAIMED_MIMES
            .iter()
            .map(|mime| Ok(format!("{mime}: already {DESKTOP_ID}")))
            .collect();
    }
    let tails: [Vec<String>; 2] = std::array::from_fn(|i| match &prior {
        PriorMimeapps::Present { content, .. } if was[i] != DESKTOP_ID => {
            user_handlers(content, CLAIMED_MIMES[i], DESKTOP_ID)
        }
        _ => Vec::new(),
    });
    let (final_text, claimed_now) = match stage_claim(&path, &was, &tails, &prior, &mut budget) {
        Ok(prepared) => prepared,
        Err(refusal) => return vec![Err(refusal)],
    };
    if Instant::now() >= budget.deadline { return vec![Err(deadline_refusal(&path))]; }
    let published = match publish_claim(&path, &prior, final_text, &claimed_now, &tails) {
        Ok(published) => published,
        Err(refusal) => return vec![Err(refusal)],
    };
    match verify_claimed(&path, &was, &mut budget) {
        Ok(lines) => {
            let live_intact = match &published {
                Some(pub_rec) => published_matches_live(&path, pub_rec),
                None => prior_matches_live(&path, &prior),
            };
            if !live_intact {
                return vec![Err(concurrent_edit(&path))];
            }
            lines.into_iter().map(Ok).collect()
        }
        Err(err) => {
            // Restore published mimeapps.list before optional shadowing diagnostics so an outer timeout cannot leave a failed claim installed.
            let rb_err = published.as_ref().and_then(|pub_rec| rollback_published(&path, &prior, pub_rec).err());
            let mut refusal = match err {
                VerifyError::Refusal(refusal) => refusal,
                VerifyError::Mismatch(mime, now) => claim_mismatch(mime, &now, budget.deadline),
            };
            if let Some(rb_err) = rb_err {
                refusal.text.push_str(&format!("; rollback of {} failed: {}", shown_path(&path), rb_err));
            }
            vec![Err(refusal)]
        }
    }
}

enum VerifyError { Refusal(Refusal), Mismatch(&'static str, String) }

fn verify_claimed(path: &Path, was: &[String], budget: &mut ResolverBudget) -> Result<Vec<String>, VerifyError> {
    for mime in CLAIMED_MIMES {
        // xdg-mime exits 0 whatever it wrote, so every claimed key is read back after publish.
        let now = query_default_for(mime, budget).map_err(VerifyError::Refusal)?;
        if now != DESKTOP_ID { return Err(VerifyError::Mismatch(mime, now)); }
    }
    Ok(CLAIMED_MIMES.iter().enumerate().map(|(i, mime)| {
        if was[i] == DESKTOP_ID {
            format!("{mime}: already {DESKTOP_ID}")
        } else {
            format!("{mime}: {DESKTOP_ID}, was {}; staged via xdg-mime and written to {}", handler_name(&was[i]), shown_path(path))
        }
    }).collect())
}

fn claim_mismatch(mime: &str, now: &str, deadline: Instant) -> Refusal {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if Instant::now() < deadline
        && let Some(shadow) = config_home().ok().and_then(|dir| shadowing_mimeapps_for_before(&dir, &desktops, mime, now, Some(deadline)))
    {
        return format!(
            "xdg-mime default exited 0 but {} still resolves to {}. {} defines it in [Default Applications] and takes precedence over mimeapps.list",
            mime, handler_name(now), shown_path(&shadow)
        ).into();
    }
    format!(
        "xdg-mime default exited 0 but {} still resolves to {}; the desktop skips an entry whose Exec is not on PATH, so check that flea is",
        mime, handler_name(now)
    ).into()
}

pub(super) fn release_mimes_before(op_deadline: Instant) -> Vec<Result<String, Refusal>> {
    let mut budget = ResolverBudget::start_before(op_deadline, RELEASE_RESOLVER_BUDGET);
    let path = match mimeapps_path() {
        Ok(p) => p,
        Err(e) => return vec![Err(e.into())],
    };
    let prior = match snapshot_mimeapps(&path) {
        Ok(prior) => prior,
        Err(refusal) => return vec![Err(refusal)],
    };
    let file_existed = matches!(prior, PriorMimeapps::Present { .. });
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut removed = [false; 2];
    let planned_update = if let PriorMimeapps::Present { content, .. } = &prior {
        let mut updated: Option<String> = None;
        for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
            let current = updated.as_deref().unwrap_or(content);
            if let Some(without) = drop_default(current, mime, DESKTOP_ID) {
                updated = Some(without);
                removed[i] = true;
            }
        }
        if (updated.is_some() || raw_claims_flea(content, &CLAIMED_MIMES, DESKTOP_ID))
            && let Err(refusal) = validate_prior_keys(&path, content)
        {
            return vec![Err(refusal)];
        }
        updated
    } else {
        None
    };
    if let Err(msg) = validate_resolver_inputs_before(&path, &desktops, Some(budget.deadline)) {
        return vec![Err(msg.into())];
    }
    let expected = match (prior, planned_update) {
        (PriorMimeapps::Present { mode, version, .. }, Some(updated)) => {
            if Instant::now() >= budget.deadline { return vec![Err(deadline_refusal(&path))]; }
            match replace_file_versioned(&path, &version, &updated, Some(mode))
                .map_err(VersionError::into_message)
            {
                Ok(v) => PriorMimeapps::Present { content: updated, mode: v.mode, version: v },
                Err(e) => return vec![Err(e.into())],
            }
        }
        (prior, _) => prior,
    };
    let mut out = Vec::with_capacity(CLAIMED_MIMES.len());
    for (i, mime) in CLAIMED_MIMES.iter().enumerate() {
        let now = match query_default_for(mime, &mut budget) {
            Ok(id) => id,
            Err(refusal) => { out.push(Err(refusal)); continue; }
        };
        if now == DESKTOP_ID {
            match check_external_override_before(&path, &desktops, mime, DESKTOP_ID, Some(budget.deadline)) {
                OverrideState::Named(shadow) => {
                    let is_defaults = shadow.file_name().is_some_and(|n| n.as_encoded_bytes().ends_with(b"defaults.list"));
                    let detail = if is_defaults { "defines it and takes precedence" } else { "defines it in [Default Applications] and takes precedence over mimeapps.list" };
                    out.push(Err(format!("{mime}: still resolves to {DESKTOP_ID}; {} {detail}", shown_path(&shadow)).into()));
                }
                OverrideState::Unreadable(shadow) => {
                    out.push(Err(format!("{mime}: still resolves to {DESKTOP_ID}; {} exists outside {} and could not be verified", shown_path(&shadow), shown_path(&path)).into()));
                }
                OverrideState::TimedOut => {
                    out.push(Err(format!("{mime}: still resolves to {DESKTOP_ID}; timed out verifying external overrides outside {}", shown_path(&path)).into()));
                }
                OverrideState::None => {
                    let suffix = format!("xdg-mime still returns {DESKTOP_ID} with no explicit Flea default");
                    let line = if removed[i] {
                        format!("{mime}: Flea's entry removed from {}; {suffix}", shown_path(&path))
                    } else if file_existed {
                        format!("{mime}: nothing to undo, {} does not name {DESKTOP_ID} ({suffix})", shown_path(&path))
                    } else {
                        format!("{mime}: nothing to undo, {} does not exist ({suffix})", shown_path(&path))
                    };
                    out.push(Ok(line));
                }
            }
            continue;
        }
        let line = if removed[i] {
            format!("{mime}: now {}, Flea's line removed from {}", handler_name(&now), shown_path(&path))
        } else if file_existed {
            format!("{mime}: nothing to undo, {} does not name {DESKTOP_ID}", shown_path(&path))
        } else {
            format!("{mime}: nothing to undo, {} does not exist", shown_path(&path))
        };
        out.push(Ok(line));
    }
    if !prior_matches_live(&path, &expected) {
        let conflict = concurrent_edit(&path);
        if out.iter().all(Result::is_ok) {
            return vec![Err(conflict)];
        }
        out.push(Err(conflict));
    }
    out
}

fn deadline_refusal(path: &Path) -> Refusal {
    format!("timed out before updating {}; left untouched", shown_path(path)).into()
}

fn concurrent_edit(path: &Path) -> Refusal {
    format!("{} was replaced or modified concurrently; left untouched", shown_path(path)).into()
}

pub(super) fn handler_name(id: &str) -> Cow<'_, str> {
    if id.is_empty() { Cow::Borrowed("nothing") } else { bound_utf8(id, HANDLER_DISPLAY_MAX) }
}

fn query_default_for(mime: &str, budget: &mut ResolverBudget) -> Result<String, Refusal> {
    xdg_mime_in(&["query", "default", mime], None, budget)
}

fn timed_out(args: &[&str]) -> Refusal {
    Refusal { text: format!("xdg-mime {} timed out", args.join(" ")), status: EXIT_XDG_MIME }
}

// Both stdout and stderr are bounded under the shared transaction deadline and aggregate stderr
// cap so a slow or chatty resolver cannot cause Settings to kill the CLI before cleanup/rollback.
pub(super) fn xdg_mime_in(
    args: &[&str],
    config_home_override: Option<&Path>,
    budget: &mut ResolverBudget,
) -> Result<String, Refusal> {
    if Instant::now() >= budget.deadline {
        return Err(timed_out(args));
    }
    let mut command = if args.first() == Some(&"query") {
        crate::backend::locale::command("xdg-mime")
    } else {
        Command::new("xdg-mime")
    };
    if let Some(dir) = config_home_override {
        command.env("XDG_CONFIG_HOME", dir);
    }
    let child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|_| missing_xdg_mime())?;
    let output = flea::child_output::capture_output(
        child,
        budget.deadline,
        [XDG_MIME_OUTPUT_MAX, XDG_MIME_OUTPUT_MAX],
    )
    .map_err(|e| {
        if e.kind() == std::io::ErrorKind::TimedOut { timed_out(args) } else { exited(args, None) }
    })?;
    budget.forward_stderr(&output.stderr);
    if !output.status.success() {
        return Err(exited(args, output.status.code()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub(super) fn missing_xdg_mime() -> Refusal {
    Refusal { text: "xdg-mime is not installed. Install xdg-utils.".to_string(), status: EXIT_XDG_MIME }
}

// A signal leaves no status, which reads as -1.
pub(super) fn exited(args: &[&str], code: Option<i32>) -> Refusal {
    Refusal {
        text: format!("xdg-mime {} could not finish (exit status {})", args.join(" "), code.unwrap_or(-1)),
        status: EXIT_XDG_MIME,
    }
}

fn mimeapps_path() -> Result<PathBuf, String> {
    Ok(config_home()?.join("mimeapps.list"))
}
