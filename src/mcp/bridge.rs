mod socket;

use super::catalog::{Route, Tool};
use super::shutdown::{Shutdown, WaitCancelled};
use super::{number, object, string, tool_error, unsigned, Options, ToolResult};
use crate::ipc::{agent_wire as rpc, endpoint};
use crate::jsondoc::{self, Json};
use socket::Agent;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PROBE_TIMEOUT: Duration = Duration::from_millis(250);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_WAIT_TIMEOUT_MS: u64 = 5_000;
const MIN_WAIT_TIMEOUT_MS: u64 = 10;
const MAX_WAIT_TIMEOUT_MS: u64 = 30_000;
// The GUI can spend one second delivering the wait and two seconds writing its reply.
const WAIT_TIMEOUT_SLACK_MS: u64 = 4_000;

pub(super) struct Bridge<'a> {
    options: Options,
    agents: HashMap<u32, Agent>,
    shutdown: &'a Shutdown,
}

struct Window {
    pid: u32,
    role: Option<String>,
}

enum CallError {
    Tool(Json),
    Cancelled,
}

impl From<Json> for CallError {
    fn from(error: Json) -> Self {
        Self::Tool(error)
    }
}

impl<'a> Bridge<'a> {
    pub(super) fn new(options: Options, shutdown: &'a Shutdown) -> Self {
        Self {
            options,
            agents: HashMap::new(),
            shutdown,
        }
    }

    pub(super) fn call(&mut self, tool: &Tool, arguments: Option<Json>) -> Option<ToolResult> {
        if tool.route == Route::Wait && self.shutdown.is_stopped() {
            return None;
        }
        match self.dispatch(tool, arguments) {
            Ok(value) => Some(Ok(value)),
            Err(CallError::Tool(error)) => Some(Err(error)),
            Err(CallError::Cancelled) => None,
        }
    }

    fn dispatch(&mut self, tool: &Tool, arguments: Option<Json>) -> Result<Json, CallError> {
        if tool.route == Route::Act {
            let message = if self.options.read_only {
                "Actions are disabled by --read-only"
            } else {
                "Tier 1 and Tier 2 actions are not enabled in this release"
            };
            return Err(tool_error("TIER_DISABLED", message).into());
        }

        let mut fields = tool.validate(arguments)?;
        let explicit = fields
            .iter()
            .position(|(key, _)| key == "pid")
            .and_then(|index| unsigned(&fields.remove(index).1))
            .map(|pid| pid as u32);
        let route = tool.route;
        let method = match route {
            Route::Windows => return self.list_windows().map_err(Into::into),
            Route::Capabilities => "agent.capabilities",
            Route::Snapshot if fields.iter().any(|(key, _)| key == "since_revision") => {
                "agent.diff"
            }
            Route::Snapshot => "agent.snapshot",
            Route::Query => "agent.query",
            Route::Wait => "agent.wait",
            Route::Act => unreachable!(),
        };
        let endpoints = self.endpoints()?;
        let pid = match explicit.or(self.options.pid) {
            Some(pid) => pid,
            None => match windows(&endpoints).as_slice() {
                [] => return Err(no_window(None).into()),
                [window] => window.pid,
                many => return Err(ambiguous(many).into()),
            },
        };
        let path = endpoints
            .iter()
            .find_map(|(candidate, path)| (*candidate == pid).then_some(path))
            .ok_or_else(|| no_window(Some(pid)))?;

        let wait_deadline =
            (route == Route::Wait).then(|| Instant::now() + wait_timeout(&mut fields));
        let params = Json::Obj(fields);
        let line = request_line(method, params);
        if line.len() > rpc::MAX_AGENT_REQ_BYTES {
            return Err(tool_error(
                "INVALID_ARGUMENTS",
                "Arguments exceed the window IPC request limit",
            )
            .into());
        }
        self.exchange(pid, path, method, &line, wait_deadline)
    }

    fn list_windows(&mut self) -> ToolResult {
        let windows = windows(&self.endpoints()?)
            .into_iter()
            .map(Window::json)
            .collect();
        let mut fields = vec![("windows".into(), Json::Arr(windows))];
        if let Some(pid) = self.options.pid {
            fields.push(("pinned_pid".into(), number(pid)));
        }
        Ok(Json::Obj(fields))
    }

    fn endpoints(&mut self) -> Result<Vec<(u32, PathBuf)>, Json> {
        let root = endpoint::runtime()
            .map_err(|error| tool_error("IPC_ERROR", format!("Flea IPC runtime: {error}")))?;
        let mut endpoints = endpoint::instances(&root)
            .map_err(|error| tool_error("IPC_ERROR", format!("Browser discovery: {error}")))?;
        endpoints.extend(
            endpoint::pickers(&root)
                .map_err(|error| tool_error("IPC_ERROR", format!("Picker discovery: {error}")))?,
        );
        endpoints.sort_by_key(|(pid, _)| *pid);
        self.agents.retain(|pid, _| {
            endpoints
                .binary_search_by_key(pid, |(candidate, _)| *candidate)
                .is_ok()
        });
        Ok(endpoints)
    }

    fn exchange(
        &mut self,
        pid: u32,
        path: &Path,
        method: &str,
        line: &str,
        wait_deadline: Option<Instant>,
    ) -> Result<Json, CallError> {
        let wait = wait_deadline.map(|deadline| (deadline, self.shutdown));
        let failure = |error: io::Error| {
            if error
                .get_ref()
                .is_some_and(|cause| cause.is::<WaitCancelled>())
            {
                CallError::Cancelled
            } else {
                ipc_error(method, pid, error).into()
            }
        };
        // Keeping the agent connection alive keeps its snapshot revision history available.
        if let Some(mut agent) = self.agents.remove(&pid) {
            match agent.exchange(line, WRITE_TIMEOUT, REPLY_TIMEOUT, wait) {
                Ok(result) => {
                    self.agents.insert(pid, agent);
                    return result.map_err(Into::into);
                }
                // The window may have received the wait once any request bytes were sent.
                Err(error)
                    if disconnected(&error)
                        && (wait_deadline.is_none() || !agent.wrote_request()) => {}
                Err(error) => return Err(failure(error)),
            }
            if wait.is_some() && self.shutdown.is_stopped() {
                return Err(CallError::Cancelled);
            }
        }
        let connect_timeout = wait_deadline.map_or(CONNECT_TIMEOUT, |deadline| {
            CONNECT_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()))
        });
        let mut agent =
            Agent::open(pid, path, connect_timeout).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                    no_window(Some(pid)).into()
                }
                _ => failure(error),
            })?;
        let result = agent
            .exchange(line, WRITE_TIMEOUT, REPLY_TIMEOUT, wait)
            .map_err(failure)?;
        self.agents.insert(pid, agent);
        result.map_err(Into::into)
    }
}

fn disconnected(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::UnexpectedEof
    )
}

fn windows(endpoints: &[(u32, PathBuf)]) -> Vec<Window> {
    let line = request_line("agent.capabilities", object([]));
    endpoints
        .iter()
        .filter_map(|(pid, path)| {
            let mut agent = Agent::open(*pid, path, PROBE_TIMEOUT).ok()?;
            let result = agent
                .exchange(&line, PROBE_TIMEOUT, PROBE_TIMEOUT, None)
                .ok()?;
            let role = match result {
                Ok(result)
                    if result.get("protocol").and_then(Json::as_str) == Some("flea-agent") =>
                {
                    result.get("role").and_then(Json::as_str).map(str::to_owned)
                }
                Err(error) if error.get("code") == Some(&number(rpc::OVERLOADED)) => None,
                _ => return None,
            };
            Some(Window { pid: *pid, role })
        })
        .collect()
}

impl Window {
    fn json(self) -> Json {
        let mut fields = vec![("pid".into(), number(self.pid))];
        if let Some(role) = self.role {
            fields.push(("role".into(), string(role)));
        }
        Json::Obj(fields)
    }
}

fn request_line(method: &str, params: Json) -> String {
    let mut line = jsondoc::render_compact(&object([
        ("jsonrpc", string(rpc::VERSION)),
        ("id", number(socket::REQUEST_ID)),
        ("method", string(method)),
        ("params", params),
    ]));
    line.push('\n');
    line
}

fn wait_timeout(fields: &mut [(String, Json)]) -> Duration {
    let timeout = fields.iter_mut().find(|(key, _)| key == "timeout_ms");
    let timeout = timeout.map_or(DEFAULT_WAIT_TIMEOUT_MS, |(_, value)| {
        let timeout = unsigned(value)
            .unwrap_or(DEFAULT_WAIT_TIMEOUT_MS)
            .clamp(MIN_WAIT_TIMEOUT_MS, MAX_WAIT_TIMEOUT_MS);
        *value = number(timeout);
        timeout
    });
    Duration::from_millis(timeout + WAIT_TIMEOUT_SLACK_MS)
}

fn no_window(pid: Option<u32>) -> Json {
    tool_error(
        "NO_WINDOW",
        pid.map_or_else(
            || "No running Flea windows".into(),
            |pid| format!("No running Flea window for PID {pid}"),
        ),
    )
}

fn ambiguous(windows: &[Window]) -> Json {
    object([
        ("code", string("AMBIGUOUS_WINDOW")),
        (
            "message",
            string("Multiple Flea windows are running. Specify pid."),
        ),
        (
            "pids",
            Json::Arr(windows.iter().map(|window| number(window.pid)).collect()),
        ),
    ])
}

fn ipc_error(method: &str, pid: u32, error: io::Error) -> Json {
    tool_error("IPC_ERROR", format!("{method} on pid {pid}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_timeout_clamps_and_adds_delivery_slack() {
        assert_eq!(WAIT_TIMEOUT_SLACK_MS, 4_000);
        assert_eq!(wait_timeout(&mut []), Duration::from_millis(9_000));
        for (requested, clamped, with_slack) in [
            (0, 10, 4_010),
            (10, 10, 4_010),
            (250, 250, 4_250),
            (30_000, 30_000, 34_000),
            (999_999, 30_000, 34_000),
        ] {
            let mut fields = [("timeout_ms".into(), number(requested))];
            assert_eq!(wait_timeout(&mut fields), Duration::from_millis(with_slack));
            assert_eq!(fields[0].1, number(clamped));
        }
    }
}
