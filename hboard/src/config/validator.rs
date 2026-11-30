//! Validator for .hboard/ workflow files. M1: minimal, expands in M2.

/// A validation problem.
#[derive(Debug, Clone)]
pub struct Problem {
    pub file: String,
    pub line: usize,
    pub message: String,
}

/// Run the validator over a .hboard/ directory. Returns all problems.
pub fn validate_dir(_hboard_dir: &std::path::Path) -> Result<Vec<Problem>, String> {
    // M1: no workflow files yet; M2 fills this in.
    Ok(vec![])
}
