//! Server-rendered pages. All untrusted text is escaped.

use hboard_core::store::{Approval, Record, Step};

/// HTML-escape untrusted text.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// The login page.
pub fn render_login() -> String {
    "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard login</title></head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>".to_string()
}

/// The board page: needs-you first, then records. `project` is the selected
/// project; `projects` feeds the switcher (C8).
pub fn render_index(
    approvals: &[Approval],
    needs_check: &[Step],
    records: &[Record],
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
                "{} <a href='/?project={}'>{}</a>{} ",
                mark,
                escape_html(p),
                escape_html(p),
                end
            ));
        }
        html.push_str("</nav>");
    }
    html.push_str("<section><h2>Needs you</h2>");
    if approvals.is_empty() && needs_check.is_empty() {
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
    html.push_str("</section></body></html>");
    html
}
