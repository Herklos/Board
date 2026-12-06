pub(super) const HEALTH: &str = "/global/health";
pub(super) const CONFIG: &str = "/config";
pub(super) const MCP: &str = "/mcp";
pub(super) const SESSIONS: &str = "/session";
pub(super) const STATUS: &str = "/session/status";
pub(super) const EVENT: &str = "/event";
pub(super) const PERMISSIONS: &str = "/permission";

pub(super) fn session(id: &str) -> String {
    format!("{SESSIONS}/{id}")
}

pub(super) fn messages(id: &str) -> String {
    format!("{}/message", session(id))
}

pub(super) fn prompt(id: &str) -> String {
    format!("{SESSIONS}/{id}/prompt_async")
}

pub(super) fn abort(id: &str) -> String {
    format!("{SESSIONS}/{id}/abort")
}

pub(super) fn reply(id: &str) -> String {
    format!("{PERMISSIONS}/{id}/reply")
}
