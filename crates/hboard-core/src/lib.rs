//! hboard-core: engine, domain types, Store trait, config, guards, clock.
//! No tokio, axum, reqwest or rusqlite.

pub mod config;
pub mod engine;
pub mod product;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;

/// H1 crash-test hook. With the `failpoints` cargo feature, aborts the process
/// when `HBOARD_FAILPOINT` equals the given name. Without the feature this
/// expands to nothing, so production builds contain no failpoint code path.
#[cfg(feature = "failpoints")]
#[macro_export]
macro_rules! failpoint {
    ($name:expr) => {
        if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok($name) {
            std::process::abort();
        }
    };
}

/// H1 crash-test hook. With the `failpoints` cargo feature, aborts the process
/// when `HBOARD_FAILPOINT` equals the given name. Without the feature this
/// expands to nothing, so production builds contain no failpoint code path.
#[cfg(not(feature = "failpoints"))]
#[macro_export]
macro_rules! failpoint {
    ($name:expr) => {};
}
