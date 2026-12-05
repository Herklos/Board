//! Configuration loading and validation.

pub mod daemon;
pub mod domains;

pub mod routing;
pub mod validator;
pub mod workflows;

pub use daemon::{DaemonConfig, LimitsConfig};
pub use workflows::BoardConfig;
