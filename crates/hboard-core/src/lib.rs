//! hboard-core: engine, domain types, Store trait, config, guards, clock.
//! No tokio, axum, reqwest or rusqlite.

pub mod config;
pub mod engine;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;
pub mod tools;
