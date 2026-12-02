//! Server-rendered pages. All untrusted text is escaped.

use hboard_core::store::{Approval, Hold, Record, Step};
use std::fmt::Write as _;

/// HTML-escape untrusted text.
#[must_use]
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Percent-encode a path segment (record ids contain '#').
#[must_use]
pub fn escape_path(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(char::from(b));
        } else {
            write!(out, "%{b:02X}").unwrap_or(());
        }
    }
    out
}

/// W8-3: 44 px minimum touch targets (Apple HIG) on the server-rendered
/// pages — /pair is confirmed with a thumb on the pairing phone and /legacy
/// is the phone board. Included in the `<head>` of each page with controls.
pub const TOUCH_TARGET_CSS: &str = concat!(
    "<style>",
    "button,input,select,textarea{min-height:44px;min-width:44px;box-sizing:border-box;font-size:16px}",
    "nav a{display:inline-block;min-height:44px;line-height:44px;padding:0 8px}",
    "</style>"
);

// Constrain the inputs' intrinsic width and wrap long IDs and form labels
// without reducing the 44 px touch targets on the legacy page.
const LEGACY_LAYOUT_CSS: &str = concat!(
    "<style>",
    "body{overflow-wrap:anywhere}",
    "form{min-width:0}",
    "form input,form select,form textarea,form button{max-width:100%}",
    "</style>"
);

/// The login page.
#[must_use]
pub fn render_login() -> String {
    "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard login</title></head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>".to_string()
}

/// The board page: needs-you (approvals, holds, `needs_check`, waiting spec
/// rows) first, then records. `project` is the selected project; `projects`
/// feeds the switcher (C8).
#[must_use]
pub fn render_index(
    approvals: &[Approval],
    needs_check: &[Step],
    records: &[Record],
    holds: &[Hold],
    waiting_spec: &[Record],
    project: &str,
    projects: &[String],
) -> String {
    let mut html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard</title>{TOUCH_TARGET_CSS}{LEGACY_LAYOUT_CSS}</head><body><h1>HBoard</h1>"
    );
    if projects.len() > 1 {
        html.push_str("<nav>Project: ");
        for p in projects {
            let mark = if p == project { "<b>" } else { "" };
            let end = if p == project { "</b>" } else { "" };
            let escaped = escape_html(p);
            write!(
                html,
                "{mark} <a href='/legacy?project={escaped}'>{escaped}</a>{end} "
            )
            .unwrap_or(());
        }
        html.push_str("</nav>");
    }
    html.push_str("<section><h2>Needs you</h2>");
    if approvals.is_empty() && needs_check.is_empty() && holds.is_empty() && waiting_spec.is_empty()
    {
        html.push_str("<p>Nothing needs you right now.</p>");
    }
    for a in approvals {
        let summary = escape_html(&a.summary);
        let id = escape_html(&a.id);
        let hash = escape_html(&a.summary_hash);
        let project_html = escape_html(project);
        write!(
            html,
            "<div><b>Approval</b> <code>{id}</code><p>{summary}</p>
             <form method='post' action='/v1/approvals/{id}/decide?project={project_html}'>
             <input type='hidden' name='summary_hash' value='{hash}'>
             <input name='note' placeholder='note'>
             <button name='decision' value='approve'>Approve</button>
             <button name='decision' value='decline'>Decline</button></form></div>"
        )
        .unwrap_or(());
    }
    for s in needs_check {
        let step_id = escape_html(&s.id);
        let record_id = escape_html(&s.record_id);
        write!(
            html,
            "<div><b>needs_check</b> step <code>{step_id}</code> record <code>{record_id}</code></div>"
        )
        .unwrap_or(());
    }
    // C9: holds with their reasons, each with release/reopen/withdraw actions.
    for h in holds {
        let target = escape_html(&h.target);
        let target_path = escape_path(&h.target);
        let reason = escape_html(&h.reason);
        let p = escape_html(project);
        write!(
            html,
            "<div><b>Hold</b> <code>{target}</code> reason <code>{reason}</code> \
             <form method='post' action='/v1/holds/{target_path}/release?project={p}'><button>Release</button></form> \
             <form method='post' action='/v1/holds/{target_path}/reopen?project={p}'><input name='reason' placeholder='reason'><button>Reopen</button></form> \
             <form method='post' action='/v1/holds/{target_path}/withdraw?project={p}'><input name='reason' placeholder='reason'><button>Withdraw</button></form></div>"
        )
        .unwrap_or(());
    }
    // Spec rows waiting for approval.
    for r in waiting_spec {
        let record_id = escape_html(&r.id);
        let status = escape_html(&r.status);
        write!(
            html,
            "<div><b>spec row waiting for approval</b> <code>{record_id}</code> status <code>{status}</code></div>"
        )
        .unwrap_or(());
    }
    html.push_str("</section><section><h2>Board</h2>");
    for r in records {
        let fields: serde_json::Value =
            serde_json::from_str(&r.fields_json).unwrap_or_else(|_| serde_json::json!({}));
        let raw_title = fields.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let record_id = escape_html(&r.id);
        let kind = escape_html(&r.kind);
        let title = escape_html(raw_title);
        let team = escape_html(r.team.as_deref().unwrap_or(""));
        let status = escape_html(&r.status);
        write!(
            html,
            "<div><b>{record_id}</b> — {kind} / {title} / team {team} / status {status}</div>"
        )
        .unwrap_or(());
    }
    // C11: the New item form — files a record through POST /v1/records (UI
    // cookie only; the login wall on / protects it).
    let project_html = escape_html(project);
    write!(
        html,
        "</section><section><h2>New item</h2>\
         <form method='post' action='/v1/records?project={project_html}'>\
         <input name='kind' value='task' size='6'> \
         <input name='title' placeholder='title' required> \
         <input name='criterion' placeholder='criterion' required> \
         <input name='workflow' placeholder='workflow (coding-task)'> \
         <input name='cited' placeholder='cited spec rows, comma separated'> \
         <button>File</button></form></section></body></html>"
    )
    .unwrap_or(());
    html
}
