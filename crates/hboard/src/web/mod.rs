//! Server-rendered sign-in and pairing pages. The board is the app under /app/.

pub mod pages;

pub use pages::{escape_html, render_login, TOUCH_TARGET_CSS};
