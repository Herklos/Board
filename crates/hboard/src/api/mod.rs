//! HTTP API and auth. Two credentials: role tokens (sessions) and UI secret (person).

mod http1;
pub mod server;

pub use http1::serve;
pub use server::ApiState;
