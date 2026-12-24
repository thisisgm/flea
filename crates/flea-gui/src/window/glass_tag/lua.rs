//! The Lua chunks that own Flea's one Glassy rule inside Hyprland, shared by every running window.
use super::{APP_ID, RULE};

/// The Lua `hyprctl eval` runs after the toggle loads, so this rule wins on Flea windows.
pub fn lua_rule(opacity: Option<(f64, f64)>) -> String {
    match opacity {
        Some((active, inactive)) => format!(
            "hl.window_rule({{ name = \"{RULE}\", enabled = true, match = {{ class = \"^{}$\" }}, opacity = \"{active} {inactive}\" }})",
            APP_ID.replace('.', "\\\\.")
        ),
        None => format!("hl.window_rule({{ name = \"{RULE}\", enabled = false }})"),
    }
}

// How long a process that armed the rule before its first window mapped keeps its claim without one.
const PENDING_SECS: u32 = 30;

// Hyprland evaluates each chunk in its existing Lua state, so ownership and rule changes cannot interleave.
fn lua_owners(pid: u32, operation: &str) -> String {
    format!(
        r#"-- flea-glassy {operation} {pid}
local owners = _G.__flea_glassy_owners or {{}}
local now = os and os.time and os.time()
local live = {{}}
for _, window in ipairs(hl.get_windows()) do
    if window.class == "{APP_ID}" then live[window.pid] = true end
end
for owner, held in pairs(owners) do
    if live[owner] then owners[owner] = true
    elseif type(held) ~= "number" or not now or held < now then owners[owner] = nil end
end
"#
    )
}

/// Applies the shared rule and updates only this process's ownership; a mode switch still disables unconditionally.
pub fn lua_owned_rule(pid: u32, opacity: Option<(f64, f64)>) -> String {
    if opacity.is_none() {
        return format!(
            "{}owners[{pid}] = nil\n_G.__flea_glassy_owners = next(owners) and owners or nil\n{}",
            lua_owners(pid, "disable"),
            lua_rule(None)
        );
    }
    format!(
        "{}owners[{pid}] = live[{pid}] or now and now + {PENDING_SECS} or true\n_G.__flea_glassy_owners = owners\n{}",
        lua_owners(pid, "enable"),
        lua_rule(opacity)
    )
}

/// Retires this process atomically; the last owner clears the rule even when closing clients remain listed.
pub fn lua_exit_rule(pid: u32) -> String {
    format!(
        "{}owners[{pid}] = nil\nif next(owners) == nil then\n    _G.__flea_glassy_owners = nil\n    {}\nelse\n    _G.__flea_glassy_owners = owners\nend",
        lua_owners(pid, "exit"),
        lua_rule(None)
    )
}
