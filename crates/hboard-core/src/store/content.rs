//! Immutable document revisions and the content adapter contract.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::StoreError;

/// Optional guarantees advertised by a content adapter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "adapter capability flags are independent"
)]
pub struct ContentCapabilities {
    /// Successful writes are durable.
    pub durable_write: bool,
    /// Markdown bodies are supported.
    pub markdown_body: bool,
    /// Typed fields are stored and filterable.
    pub structured_fields: bool,
    /// Typed document relations can be stored.
    pub typed_links: bool,
    /// Older revisions stay readable.
    pub revision_history: bool,
    /// External edits can be detected cheaply.
    pub external_edit_detection: bool,
    /// Filtering by kind and field is supported.
    pub list_filter: bool,
}

/// An immutable document revision, addressed by document and revision IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Revision {
    /// Engine record ID.
    pub doc_id: String,
    /// Revision ID within the document.
    pub revision_id: String,
    /// Hex SHA-256 of the canonical body and fields.
    pub digest: String,
    /// Document kind.
    pub kind: String,
    /// Markdown body.
    pub body: String,
    /// Structured JSON fields.
    pub fields: Value,
    /// Typed relations encoded as JSON.
    pub links: Value,
    /// Revision author.
    pub author: String,
    /// Creation timestamp.
    pub created_at: String,
}

/// Hash version 1: a domain prefix followed by compact JSON array [body, fields].
/// Object keys are sorted by UTF-8 bytes at every depth. Arrays retain order,
/// strings retain their original code points, and numbers use `serde_json` spelling.
#[must_use]
pub fn content_digest(body: &str, fields: &Value) -> String {
    let mut encoded = String::from("hboard-content-v1\n[");
    encoded.push_str(&Value::String(body.into()).to_string());
    encoded.push(',');
    canonical_json(fields, &mut encoded);
    encoded.push(']');
    hex::encode(Sha256::digest(encoded.as_bytes()))
}

fn canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(object) => {
            out.push('{');
            let mut keys: Vec<_> = object.keys().collect();
            keys.sort_unstable();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical_json(&object[key], out);
            }
            out.push('}');
        }
        Value::Array(values) => {
            out.push('[');
            for (index, item) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            out.push_str(&value.to_string());
        }
    }
}

impl Revision {
    /// Check the stored digest against the content and the engine's expected digest.
    ///
    /// # Errors
    ///
    /// Returns a conflict when the digests disagree.
    pub fn verify_digest(&self, expected: &str) -> Result<(), StoreError> {
        if self.digest != expected || self.digest != content_digest(&self.body, &self.fields) {
            return Err(StoreError::Conflict("content_digest_mismatch".into()));
        }
        Ok(())
    }
}

/// Storage for immutable revisions. Publication retries may repeat a write.
/// Adapters must accept identical replays and refuse replacement at the same IDs.
pub trait ContentStore: Send + Sync {
    /// Report supported capabilities.
    fn content_capabilities(&self) -> ContentCapabilities {
        ContentCapabilities::default()
    }

    /// Write a revision durably.
    ///
    /// # Errors
    ///
    /// Returns an error on unsupported writes, digest mismatch, or ID conflict.
    fn put_revision(&self, _revision: &Revision) -> Result<(), StoreError> {
        Err(StoreError::Backend("content_write_not_supported".into()))
    }

    /// Read by IDs and verify against the expected digest.
    ///
    /// # Errors
    ///
    /// Returns an error on unsupported reads, missing rows, or digest mismatch.
    fn read_revision(
        &self,
        _doc_id: &str,
        _revision_id: &str,
        _expected_digest: &str,
    ) -> Result<Revision, StoreError> {
        Err(StoreError::Backend("content_read_not_supported".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::content_digest;
    use serde_json::json;

    #[test]
    fn fixed_digest_vectors() {
        assert_eq!(
            content_digest("", &json!({})),
            "ed90d0744508ac661d2191a666c834f469131cebdd35e3f05d21c263bd6ea603"
        );
        assert_eq!(
            content_digest("é\r\n", &json!({"z": [true, null], "a": {"b": 2, "a": 1}})),
            "07db847d9b043a519d51772b528062b59b54900f52742fb1559c5b000833e7b6"
        );
    }
}
