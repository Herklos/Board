//! Configuration loading and validation.

pub mod daemon;
pub mod validator;
pub mod workflows;

pub use daemon::DaemonConfig;
pub use workflows::BoardConfig;
