//! HTTP API and auth. Two credentials: role tokens (sessions) and UI secret (person).

mod http1;
mod owner_info;
pub mod server;

pub use http1::serve;
pub use owner_info::SettingsPaths;
pub use server::ApiState;
