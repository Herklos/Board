#![deny(clippy::unwrap_used, clippy::expect_used)]

//! HBoard v0 library crate (the binary in main.rs is a thin CLI over this).

pub mod api;
pub mod config;
pub mod engine;
pub mod mcp;
pub mod store;
pub mod web;
