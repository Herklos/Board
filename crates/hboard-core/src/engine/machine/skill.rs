//! Validation of advisory skill identity at join.

use super::{err, papercut, EngineError};

pub(super) fn parse_session_skill(
    value: &serde_json::Value,
) -> Result<crate::store::SessionSkill, EngineError> {
    let invalid = || {
        err(
        "invalid_skill",
        "Skill identity is malformed or contains credential-like text.",
        "Provide a directory name of 1–64 ASCII letters, digits, underscores or hyphens and a 64-digit SHA-256 hex digest.",
    )
    };
    let fields = value
        .as_object()
        .filter(|fields| fields.len() == 2)
        .ok_or_else(invalid)?;
    let name = fields
        .get("name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)?;
    let digest = fields
        .get("digest")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)?;
    if !(1..=64).contains(&name.len())
        || digest.len() != 64
        || papercut::validate_papercut_text(name).is_err()
        || papercut::validate_papercut_text(digest).is_err()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid());
    }
    Ok(crate::store::SessionSkill {
        name: name.into(),
        digest: digest.to_ascii_lowercase(),
    })
}

#[cfg(test)]
mod session_skill_tests {
    use super::parse_session_skill;
    use serde_json::json;

    #[test]
    fn validates_advisory_skill_identity() {
        let digest = "A".repeat(64);
        let skill = parse_session_skill(&json!({"name":"review_v2", "digest":digest})).unwrap();
        assert_eq!(skill.digest, "a".repeat(64));
        for name in [
            String::new(),
            "a".repeat(65),
            "../review".into(),
            "réview".into(),
            format!("ghp_{}", "x".repeat(20)),
        ] {
            parse_session_skill(&json!({"name":name, "digest":digest})).unwrap_err();
        }
        for bad in [
            "a".repeat(63),
            "a".repeat(65),
            "z".repeat(64),
            format!("aiza{}", "b".repeat(60)),
        ] {
            parse_session_skill(&json!({"name":"review", "digest":bad})).unwrap_err();
        }
        parse_session_skill(&json!({"name":"review"})).unwrap_err();
        parse_session_skill(&json!(null)).unwrap_err();
    }
}
