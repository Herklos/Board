//! How a session connects to the board.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// The way an agent session connects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionAdapter {
    /// An owner starts the harness, which connects through the MCP shim.
    #[default]
    Attach,
}

impl SessionAdapter {
    /// The stable wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attach => "attach",
        }
    }
}

/// The supplied session adapter name is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownSessionAdapter;

impl fmt::Display for UnknownSessionAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("unknown session adapter")
    }
}

impl std::error::Error for UnknownSessionAdapter {}

impl FromStr for SessionAdapter {
    type Err = UnknownSessionAdapter;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "attach" => Ok(Self::Attach),
            _ => Err(UnknownSessionAdapter),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionAdapter, UnknownSessionAdapter};

    #[test]
    fn session_adapter_round_trips() {
        let adapter = SessionAdapter::default();
        assert_eq!(adapter, SessionAdapter::Attach);
        assert_eq!(adapter.as_str(), "attach");
        assert_eq!(adapter.as_str().parse(), Ok(adapter));
        assert_eq!(serde_json::to_string(&adapter).unwrap(), r#""attach""#);
        assert_eq!(
            serde_json::from_str::<SessionAdapter>(r#""attach""#).unwrap(),
            adapter
        );
        for name in ["drive", "", "ATTACH"] {
            assert_eq!(name.parse::<SessionAdapter>(), Err(UnknownSessionAdapter));
        }
    }
}
