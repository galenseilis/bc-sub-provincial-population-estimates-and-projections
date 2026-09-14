//! Local version manifest for the pulled data.
//!
//! The BC Data Catalog does not version resources, so `bc-pop pull` records
//! per-resource content hashes. Whenever any dataset changes, a new immutable
//! snapshot is written under `data/versions/` and the manifest below is
//! updated. The latest download is always mirrored in `data/raw/`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::api::Resource;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub package_id: String,
    pub package_name: String,
    pub package_title: String,
    /// Catalogue metadata_modified stamp at last pull.
    pub package_last_modified: String,
    pub latest_version: u64,
    /// Per-resource current state (latest snapshot each resource was seen in).
    pub resources: BTreeMap<String, ResourceStatus>,
    pub versions: Vec<VersionRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceStatus {
    pub name: String,
    pub slug: String,
    pub filename: String,
    pub url: String,
    /// Catalogue `last_modified` stamp.
    #[serde(default)]
    pub last_modified: Option<String>,
    pub sha256: String,
    pub size: u64,
    pub seen_in_version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRecord {
    pub version: u64,
    pub timestamp: String,
    pub dir: String,
    pub changed: Vec<String>,
    pub sha256_per_resource: BTreeMap<String, String>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest {
            package_id: String::new(),
            package_name: String::new(),
            package_title: String::new(),
            package_last_modified: String::new(),
            latest_version: 0,
            resources: BTreeMap::new(),
            versions: Vec::new(),
        }
    }
}

/// Path to the manifest inside a data dir.
pub fn manifest_path(data_dir: &Path) -> PathBuf {
    data_dir.join("manifest.json")
}

pub fn load(data_dir: &Path) -> Result<Manifest> {
    let path = manifest_path(data_dir);
    if !path.exists() {
        return Ok(Manifest::default());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}

pub fn save(data_dir: &Path, m: &Manifest) -> Result<()> {
    let path = manifest_path(data_dir);
    let text = serde_json::to_string_pretty(m)?;
    std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))
}

/// Build a URL-safe slug from an arbitrary resource name, e.g.
/// `"Health Service Delivery Areas"` -> `"health-service-delivery-areas"`.
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Snapshot directory name: `0001-2026-09-14-a1b2c3d4`.
pub fn snapshot_dir_name(version: u64, timestamp: &str, short_hash: &str) -> String {
    let date = &timestamp[..10.min(timestamp.len())];
    format!("{version:04}-{date}-{short_hash}")
}

impl ResourceStatus {
    pub fn from_resource(
        r: &Resource,
        slug: &str,
        filename: &str,
        sha256: String,
        size: u64,
    ) -> Self {
        ResourceStatus {
            name: r.name.clone(),
            slug: slug.to_string(),
            filename: filename.to_string(),
            url: r.url.clone(),
            last_modified: r.last_modified.clone(),
            sha256,
            size,
            seen_in_version: 0,
        }
    }
}
