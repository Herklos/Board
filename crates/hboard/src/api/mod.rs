//! HTTP API and auth. Two credentials: role tokens (sessions) and UI secret (person).

mod http1;
mod owner_info;
mod roles;
pub mod server;

pub use http1::serve;
pub use owner_info::SettingsPaths;
pub use server::ApiState;
mod runner_metadata;
pub use runner_metadata::RunnerMetadata;
