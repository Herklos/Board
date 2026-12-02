#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! The hboard-core store conformance suite, run against the SQLite adapter.

use hboard_sqlite::SqliteStore;

#[test]
fn sqlite_passes_store_conformance() {
    let store = SqliteStore::in_memory().unwrap();
    hboard_core::testing::run_store_conformance(&store).unwrap();
}

#[test]
fn sqlite_file_backed_passes_store_conformance() {
    let dir = std::env::temp_dir().join(format!(
        "hboard-sqlite-conf-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let store = SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap();
    hboard_core::testing::run_store_conformance(&store).unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn sqlite_passes_transaction_conformance() {
    let store = SqliteStore::in_memory().unwrap();
    hboard_core::testing::run_transaction_conformance(&store).unwrap();
}

#[test]
fn sqlite_content_conformance() {
    let store = SqliteStore::in_memory().unwrap();
    hboard_core::testing::content_conformance(&store).unwrap();
}
