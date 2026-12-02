//! Server-rendered pages: sign-in and pairing only. The board itself is the
//! app under `/app/`. All untrusted text is escaped.

/// HTML-escape untrusted text.
#[must_use]
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// 44 px minimum touch targets (Apple HIG) on the server-rendered pages:
/// `/login` and `/pair` are used with a thumb on a phone. Included in the
/// `<head>` of each page with controls.
pub const TOUCH_TARGET_CSS: &str = concat!(
    "<style>",
    "button,input,select,textarea{min-height:44px;min-width:44px;box-sizing:border-box;font-size:16px}",
    "nav a{display:inline-block;min-height:44px;line-height:44px;padding:0 8px}",
    "body{overflow-wrap:anywhere}",
    "form{min-width:0}",
    "form input,form button{max-width:100%}",
    "</style>"
);

/// The login page.
#[must_use]
pub fn render_login() -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard login</title>{TOUCH_TARGET_CSS}</head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>"
    )
}
