//! Server-rendered pages. All untrusted text is escaped.

use hboard_core::store::{Approval, Hold, Record, Step};

/// HTML-escape untrusted text.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Percent-encode a path segment (record ids contain '#').
pub fn escape_path(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// The login page.
pub fn render_login() -> String {
    "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard login</title></head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>".to_string()
}

/// The board page: needs-you (approvals, holds, needs_check, waiting spec
/// rows) first, then records. `project` is the selected project; `projects`
/// feeds the switcher (C8).
#[allow(clippy::too_many_arguments)]
pub fn render_index(
    approvals: &[Approval],
    needs_check: &[Step],
    records: &[Record],
    holds: &[Hold],
    waiting_spec: &[Record],
    project: &str,
    projects: &[String],
) -> String {
    let mut html = String::from(
        "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard</title></head><body><h1>HBoard</h1>",
    );
    if projects.len() > 1 {
        html.push_str("<nav>Project: ");
        for p in projects {
            let mark = if p == project { "<b>" } else { "" };
            let end = if p == project { "</b>" } else { "" };
            html.push_str(&format!(
                "{} <a href='/legacy?project={}'>{}</a>{} ",
                mark,
                escape_html(p),
                escape_html(p),
                end
            ));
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
        html.push_str(&format!(
            "<div><b>Approval</b> <code>{}</code><p>{}</p>
             <form method='post' action='/v1/approvals/{}/decide?project={}'>
             <input type='hidden' name='summary_hash' value='{}'>
             <input name='note' placeholder='note'>
             <button name='decision' value='approve'>Approve</button>
             <button name='decision' value='decline'>Decline</button></form></div>",
            id,
            summary,
            id,
            escape_html(project),
            hash
        ));
    }
    for s in needs_check {
        html.push_str(&format!(
            "<div><b>needs_check</b> step <code>{}</code> record <code>{}</code></div>",
            escape_html(&s.id),
            escape_html(&s.record_id)
        ));
    }
    // C9: holds with their reasons, each with release/reopen/withdraw actions.
    for h in holds {
        let target = escape_html(&h.target);
        let target_path = escape_path(&h.target);
        let reason = escape_html(&h.reason);
        let p = escape_html(project);
        html.push_str(&format!(
            "<div><b>Hold</b> <code>{}</code> reason <code>{}</code> \
             <form method='post' action='/v1/holds/{}/release?project={}'><button>Release</button></form> \
             <form method='post' action='/v1/holds/{}/reopen?project={}'><input name='reason' placeholder='reason'><button>Reopen</button></form> \
             <form method='post' action='/v1/holds/{}/withdraw?project={}'><input name='reason' placeholder='reason'><button>Withdraw</button></form></div>",
            target, reason, target_path, p, target_path, p, target_path, p
        ));
    }
    // Spec rows waiting for approval.
    for r in waiting_spec {
        html.push_str(&format!(
            "<div><b>spec row waiting for approval</b> <code>{}</code> status <code>{}</code></div>",
            escape_html(&r.id),
            escape_html(&r.status)
        ));
    }
    html.push_str("</section><section><h2>Board</h2>");
    for r in records {
        let fields: serde_json::Value =
            serde_json::from_str(&r.fields_json).unwrap_or(serde_json::json!({}));
        let title = fields.get("title").and_then(|v| v.as_str()).unwrap_or("");
        html.push_str(&format!(
            "<div><b>{}</b> — {} / {} / team {} / status {}</div>",
            escape_html(&r.id),
            escape_html(&r.kind),
            escape_html(title),
            escape_html(r.team.as_deref().unwrap_or("")),
            escape_html(&r.status)
        ));
    }
    // C11: the New item form — files a record through POST /v1/records (UI
    // cookie only; the login wall on / protects it).
    html.push_str(&format!(
        "</section><section><h2>New item</h2>\
         <form method='post' action='/v1/records?project={}'>\
         <input name='kind' value='task' size='6'> \
         <input name='title' placeholder='title' required> \
         <input name='criterion' placeholder='criterion' required> \
         <input name='workflow' placeholder='workflow (coding-task)'> \
         <input name='cited' placeholder='cited spec rows, comma separated'> \
         <button>File</button></form></section></body></html>",
        escape_html(project)
    ));
    html
}
