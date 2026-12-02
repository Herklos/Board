//! Embedded web UI: server-rendered HTML pages. No framework, no build step.

pub mod pages;

pub use pages::{escape_html, render_index, render_login, TOUCH_TARGET_CSS};
