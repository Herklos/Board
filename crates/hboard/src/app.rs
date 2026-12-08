//! S1: the embedded static app bundle, served under `/app/` without a login
//! (the app must load before it can ask for one, so the bundle contains no
//! data and no secret, ever). The bundle itself is embedded by build.rs into
//! `APP_FILES`; `HBOARD_APP_DIR` overrides the folder at start-up and files are
//! then read from disk on every request.

use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::api::ApiState;

include!(concat!(env!("OUT_DIR"), "/app_bundle.rs"));

/// Where the embedded app bundle came from (`dist` or `placeholder`).
pub const EMBEDDED_SOURCE: &str = env!("HB_APP_SOURCE");

/// S1 CSP for `/app/`: self-contained scripts/styles only. S6 (the Exact
/// spike) will tighten or extend this policy; do not weaken it here.
pub const APP_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// What `/v1/status` reports under `app`, computed once at start-up.
#[derive(Clone, Debug)]
pub struct AppInfo {
    /// Bundle origin: `dist`, `placeholder`, or `dir` when `HBOARD_APP_DIR` is set.
    pub source: String,
    /// First 16 hex chars of the SHA-256 over sorted (path, bytes).
    pub hash: String,
}

impl AppInfo {
    /// The embedded bundle (source from build.rs: "dist" or "placeholder").
    #[must_use]
    pub fn embedded() -> Self {
        AppInfo {
            source: EMBEDDED_SOURCE.to_string(),
            hash: hash_files(APP_FILES.iter().map(|&(p, b)| (p, b))),
        }
    }
}

/// SHA-256 over sorted (path, bytes), first 16 hex chars.
pub fn hash_files<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    let mut h = Sha256::new();
    for (p, b) in files {
        h.update(p.as_bytes());
        h.update([0u8]);
        h.update(b);
        h.update([0u8]);
    }
    let full = hex::encode(h.finalize());
    full[..16].to_string()
}

/// Start-up resolution of the bundle: `HBOARD_APP_DIR` when set (refuses to
/// start without an index.html in it, E-CFG-041), else the embedded bundle.
///
/// # Errors
///
/// Returns a message prefixed with `E-CFG-041` when `HBOARD_APP_DIR` is set
/// but contains no `index.html`, or when a file in that directory cannot be read.
pub fn startup_app() -> Result<(AppInfo, Option<PathBuf>), String> {
    match std::env::var("HBOARD_APP_DIR") {
        Ok(dir) if !dir.is_empty() => {
            let root = PathBuf::from(&dir);
            if !root.join("index.html").is_file() {
                return Err(format!(
                    "E-CFG-041: HBOARD_APP_DIR={dir} has no index.html; refusing to start (unset HBOARD_APP_DIR to serve the embedded bundle)"
                ));
            }
            let mut files: Vec<(String, Vec<u8>)> = vec![];
            walk_dir(&root, &root, &mut files)?;
            files.sort_by(|a, b| a.0.cmp(&b.0));
            let hash = hash_files(files.iter().map(|(p, b)| (p.as_str(), b.as_slice())));
            Ok((
                AppInfo {
                    source: "dir".into(),
                    hash,
                },
                Some(root),
            ))
        }
        _ => Ok((AppInfo::embedded(), None)),
    }
}

fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| {
            format!(
                "E-CFG-041: HBOARD_APP_DIR unreadable: {}: {}",
                dir.display(),
                e
            )
        })?
        .map(|e| {
            e.map_err(|e| {
                format!(
                    "E-CFG-041: HBOARD_APP_DIR unreadable: {}: {}",
                    dir.display(),
                    e
                )
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            walk_dir(root, &p, out)?;
        } else {
            let rel = p
                .strip_prefix(root)
                .map_err(|_err| "E-CFG-041: HBOARD_APP_DIR path escapes the folder".to_string())?
                .to_str()
                .ok_or_else(|| "E-CFG-041: non-utf8 path in HBOARD_APP_DIR".to_string())?
                .replace('\\', "/");
            let bytes = std::fs::read(&p).map_err(|e| {
                format!(
                    "E-CFG-041: HBOARD_APP_DIR unreadable: {}: {}",
                    p.display(),
                    e
                )
            })?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// One in-tree content-type table.
#[must_use]
pub fn content_type(path: &str) -> &'static str {
    let ext = match path.rsplit_once('.') {
        Some((_, e)) => e.to_ascii_lowercase(),
        None => return "application/octet-stream",
    };
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// A file name carrying a hash of 8+ hex chars before the extension gets
/// immutable caching.
#[must_use]
pub fn is_hashed_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = match name.rsplit_once('.') {
        Some((s, _)) => s,
        None => name,
    };
    stem.chars()
        .rev()
        .take_while(char::is_ascii_hexdigit)
        .count()
        >= 8
}

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn pct_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let current = bytes.get(index)?;
        if *current == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let high = hexval(*bytes.get(index + 1)?)?;
            let low = hexval(*bytes.get(index + 2)?)?;
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(*current);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn path_ok(p: &str) -> bool {
    if p.is_empty() || p.starts_with('/') || p.contains('\\') || p.contains('\0') {
        return false;
    }
    p.split('/').all(|seg| !seg.is_empty() && seg != "..")
}

/// S1 path safety: raw `/app/...` URI path -> safe relative path, checked
/// after one round AND after a second round of percent-decoding. None means
/// 404 — never 400, and never a hint why.
#[must_use]
pub fn safe_rel_path(raw: &str) -> Option<String> {
    let rest = raw.strip_prefix("/app/")?;
    if rest.is_empty() {
        return Some("index.html".to_string());
    }
    let once = pct_decode(rest)?;
    if !path_ok(&once) {
        return None;
    }
    let twice = pct_decode(&once)?;
    if !path_ok(&twice) {
        return None;
    }
    Some(twice)
}

fn has_extension(rel: &str) -> bool {
    rel.rsplit('/').next().unwrap_or(rel).contains('.')
}

/// Read one file: from the override folder on disk (canonicalised, must stay
/// inside it — a symlink pointing out is 404), else from the embedded table.
fn resolve_file(state: &ApiState, rel: &str) -> Option<(Vec<u8>, String)> {
    if let Some(dir) = &state.app_dir {
        let root = dir.canonicalize().ok()?;
        let canon = root.join(rel).canonicalize().ok()?;
        if !canon.starts_with(&root) {
            return None;
        }
        let bytes = std::fs::read(&canon).ok()?;
        Some((bytes, content_type(rel).to_string()))
    } else {
        APP_FILES
            .iter()
            .find(|(p, _)| *p == rel)
            .map(|(p, b)| (b.to_vec(), content_type(p).to_string()))
    }
}

/// True when the served bundle holds this file (the fallback bundle has no icons).
pub(crate) fn has_file(state: &ApiState, rel: &str) -> bool {
    resolve_file(state, rel).is_some()
}

/// GET /app -> 308 /app/.
pub async fn app_redirect() -> Response {
    (
        StatusCode::PERMANENT_REDIRECT,
        [(header::LOCATION, "/app/")],
    )
        .into_response()
}

/// GET/HEAD /app/ and /app/{*path}. Other methods: 405 (the router also
/// answers 405 for them). No login: the bundle has no data and no secret.
pub async fn app_file(State(state): State<Arc<ApiState>>, req: Request) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let raw = req.uri().path().to_string();
    let Some(rel) = safe_rel_path(&raw) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (bytes, ctype) = if let Some(f) = resolve_file(&state, &rel) {
        f
    } else {
        // A path with an extension that is not a file is 404; a path
        // without an extension serves index.html (the SPA fallback).
        if has_extension(&rel) {
            return StatusCode::NOT_FOUND.into_response();
        }
        match resolve_file(&state, "index.html") {
            Some(f) => f,
            None => return StatusCode::NOT_FOUND.into_response(),
        }
    };
    let hashed = is_hashed_name(&rel);
    let cache: &'static str = if hashed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let etag = format!("\"{}-{}\"", state.app.hash, rel);
    let if_none_match = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(std::string::ToString::to_string);
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ctype)
        .header(header::CONTENT_SECURITY_POLICY, APP_CSP)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CACHE_CONTROL, cache);
    if !hashed {
        if if_none_match.as_deref() == Some(etag.as_str()) {
            return builder
                .status(StatusCode::NOT_MODIFIED)
                .header(header::ETAG, etag)
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
        builder = builder.header(header::ETAG, etag);
    }
    let body = if req.method() == Method::HEAD {
        Body::empty()
    } else {
        Body::from(bytes)
    };
    builder
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}
