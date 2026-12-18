use crate::error::{OurVideoError, Result};
use crate::scene::{QualityTier, SmartPrecompEngine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONTROL_PORT: u16 = 47010;
pub const DEFAULT_SYNC_PORT: u16 = 47020;
pub const DEFAULT_BAKER_PORT: u16 = 47030;
pub const MAX_CONTROL_LINE_BYTES: usize = 4 * 1024 * 1024;
pub const CONTROL_PROTOCOL_VERSION: &str = "ourvideo.control.v1";

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlRequest {
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlResponse {
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ControlError>,
}

impl ControlResponse {
    pub fn ok(id: impl Into<String>, result: serde_json::Value) -> Self {
        Self {
            id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: impl Into<String>, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ok: false,
            result: None,
            error: Some(ControlError {
                code: code.into(),
                message: message.into(),
                details: None,
            }),
        }
    }
}

pub fn generate_random_hex_token(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn hmac_proof(token_hex: &str, domain: &str, first_nonce: &str, second_nonce: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(token_hex.as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(domain.as_bytes());
    mac.update(b":");
    mac.update(first_nonce.as_bytes());
    mac.update(b":");
    mac.update(second_nonce.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn verify_hmac_proof(
    token_hex: &str,
    domain: &str,
    first_nonce: &str,
    second_nonce: &str,
    candidate_hex: &str,
) -> bool {
    let expected = hmac_proof(token_hex, domain, first_nonce, second_nonce);
    if expected.len() != candidate_hex.len() {
        return false;
    }
    // Constant-time comparison
    let mut diff = 0u8;
    for (a, b) in expected.bytes().zip(candidate_hex.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

pub fn token_file_path(token_dir: &Path, port: u16) -> PathBuf {
    token_dir.join(format!("{port}.token"))
}

pub fn write_auth_token(token_dir: &Path, port: u16, token: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(token_dir)?;
    let path = token_file_path(token_dir, port);
    std::fs::write(&path, token)?;
    Ok(path)
}

pub fn read_auth_token(token_dir: &Path, port: u16) -> Result<String> {
    let path = token_file_path(token_dir, port);
    let raw = std::fs::read_to_string(&path)?;
    Ok(raw.trim().to_string())
}

/// Returns true if the path uses a Windows UNC / network share prefix (`\\host\share` or `//host/share`).
pub fn is_unc_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        // Allow local verbatim disk prefixes like `\\?\C:\...` only if NOT `\\?\UNC\...`
        let upper = raw.to_ascii_uppercase();
        if upper.starts_with(r"\\?\UNC\") || upper.starts_with("//?/UNC/") {
            return true;
        }
        if upper.starts_with(r"\\?\") && raw.len() >= 6 && raw.as_bytes()[5] == b':' {
            return false;
        }
        return true;
    }
    matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(p))
            if matches!(
                p.kind(),
                std::path::Prefix::UNC(_, _) | std::path::Prefix::VerbatimUNC(_, _)
            )
    )
}

/// Rejects path traversal (`..`), UNC network paths, and symlink/junction escapes outside `root`.
pub fn confine_path(root: &Path, candidate: &Path) -> Result<PathBuf> {
    if is_unc_path(candidate) {
        return Err(OurVideoError::PathViolation(format!(
            "UNC network path rejected: {}",
            candidate.display()
        )));
    }
    let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canonical_root.join(candidate)
    };
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::ParentDir => {
                if !normalized.pop() {
                    return Err(OurVideoError::PathViolation(format!(
                        "path escapes root: {}",
                        candidate.display()
                    )));
                }
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other),
        }
    }
    // Resolve symlinks/junctions on the deepest existing ancestor (including dangling symlinks)
    // so links cannot escape `root`.
    let mut existing = normalized.clone();
    let mut tail = Vec::new();
    while std::fs::symlink_metadata(&existing).is_err() {
        let Some(name) = existing.file_name().map(|s| s.to_os_string()) else {
            break;
        };
        tail.push(name);
        if !existing.pop() {
            break;
        }
    }
    let resolved = if let Ok(meta) = std::fs::symlink_metadata(&existing) {
        if meta.file_type().is_symlink() && !existing.exists() {
            return Err(OurVideoError::PathViolation(format!(
                "dangling symlink rejected: {}",
                existing.display()
            )));
        }
        let mut base = std::fs::canonicalize(&existing).map_err(|e| {
            OurVideoError::PathViolation(format!(
                "cannot canonicalize '{}': {e}",
                existing.display()
            ))
        })?;
        for seg in tail.into_iter().rev() {
            base.push(seg);
        }
        base
    } else {
        normalized
    };
    if is_unc_path(&resolved) || !resolved.starts_with(&canonical_root) {
        return Err(OurVideoError::PathViolation(format!(
            "path '{}' outside confined root '{}'",
            resolved.display(),
            canonical_root.display()
        )));
    }
    Ok(resolved)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BakeRequest {
    pub engine: SmartPrecompEngine,
    pub template_id: String,
    #[serde(default)]
    pub source_path: Option<String>,
    pub props: BTreeMap<String, serde_json::Value>,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub duration_frames: i64,
    pub handle_before: u32,
    pub handle_after: u32,
    pub quality_tier: QualityTier,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BakeResponse {
    pub ok: bool,
    pub content_hash: String,
    pub cache_hit: bool,
    pub alpha_mode: String,
    pub format: String,
    pub total_frames: u32,
    pub handle_before: u32,
    pub handle_after: u32,
    pub width: u32,
    pub height: u32,
    pub manifest_path: String,
    pub frame_dir: String,
    #[serde(default)]
    pub lottie_path: Option<String>,
    pub render_ms: f64,
}
