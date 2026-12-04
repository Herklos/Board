//! The board engine: a data-driven state machine over records, runs and steps.
//! Free of MCP and HTTP types so it can be tested directly.

pub mod clock;
pub mod eligibility;
pub mod guards;
pub mod landing;
pub mod lease;
pub mod machine;
pub mod pm;
pub mod session_adapter;
pub mod telemetry;
pub mod work_loop;

pub use clock::{Clock, FakeClock, RealClock};
pub use machine::{CallResult, Engine, EngineError, ToolError};
