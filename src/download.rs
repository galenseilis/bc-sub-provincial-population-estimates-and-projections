//! `pull`: download the catalogue resources, hash them, and create an
//! immutable version snapshot whenever content changes.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Utc;
use sha2::{Digest, Sha256};

use crate::api::{self, Package, Resource};
use crate::manifest::{self, ResourceStatus, VersionRecord};

/// Layout under the data dir.
#[derive(Clone)]
pub struct Layout {
    pub raw: PathBuf,
    pub long: PathBuf,
    pub plots: PathBuf,
    pub versions: PathBuf,
    pub raw_docs: PathBuf,
}

impl Layout {
    pub fn new(data_dir: &Path) -> Self {
        Layout {
            raw: data_dir.join("raw"),
            long: data_dir.join("long"),
            plots: data_dir.join("plots"),
            versions: data_dir.join("versions"),
            raw_docs: data_dir.join("raw").join("docs"),
        }
    }
}

/// What one pull found.
pub struct PullReport {
    pub resource_count: usize,
    pub changed: Vec<String>,
    pub new_version: Option<VersionRecord>,
    pub total_bytes: u64,
}

/// Download `url` to `dst`, computing SHA-256 of the body while streaming.
fn download_hashed(url: &str, dst: &Path) -> Result<(u64, String)> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(120))
        .user_agent(api::AGENT_USER_AGENT)
        .build();
    let resp = agent
        .get(url)
        .call()
        .with_context(|| format!("GET {url}"))?;
    let mut body = resp.into_reader();
    let mut file = File::create(dst).with_context(|| format!("create {}", dst.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = body
            .read(&mut buf)
            .with_context(|| format!("read body of {url}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .with_context(|| format!("write {}", dst.display()))?;
        total += n as u64;
    }
    file.flush()?;
    Ok((total, hex::encode(hasher.finalize())))
}

/// Data download descriptors for a package: each data resource gets a stable
/// local filename derived from its display name.
pub fn data_descriptors(package: &Package) -> Vec<(&Resource, String)> {
    package
        .resources
        .iter()
        .filter(|r| r.is_data())
        .map(|r| (r, format!("{}.csv", manifest::slugify(&r.name))))
        .collect()
}

/// Non-data resources (e.g. the methodology PDF) are stashed under
/// `raw/docs/` for reference; they do not participate in versioning.
pub fn doc_descriptors(package: &Package) -> Vec<(&Resource, String)> {
    package
        .resources
        .iter()
        .filter(|r| !r.is_data())
        .map(|r| {
            let ext = if r.format.is_empty() {
                "bin".to_string()
            } else {
                r.format.to_ascii_lowercase()
            };
            (r, format!("{}.{}", manifest::slugify(&r.name), ext))
        })
        .collect()
}

/// Download every catalogue resource into `raw/`, compare hashes against the
/// manifest, and snapshot the data files in `versions/` when anything changed.
pub fn pull(data_dir: &Path) -> Result<PullReport> {
    let layout = Layout::new(data_dir);
    fs::create_dir_all(&layout.raw)?;
    fs::create_dir_all(&layout.raw_docs)?;
    fs::create_dir_all(&layout.versions)?;

    let package = api::fetch_package().context("fetch package metadata")?;
    let mut manifest = manifest::load(data_dir)?;
    manifest.package_id = package.id.clone();
    manifest.package_name = package.name.clone();
    manifest.package_title = package.title.clone();
    manifest.package_last_modified = package.metadata_modified.clone();

    // Stream each data resource into raw/ (docs only if missing).
    let mut maybe_new: BTreeMap<String, (Resource, String, u64, String)> = BTreeMap::new();
    for (res, filename) in data_descriptors(&package) {
        let dst = layout.raw.join(&filename);
        let (size, hash) = download_hashed(&res.url, &dst)?;
        maybe_new.insert(res.id.clone(), (res.clone(), filename, size, hash));
    }
    for (res, filename) in doc_descriptors(&package) {
        let dst = layout.raw_docs.join(&filename);
        if !dst.exists() {
            download_hashed(&res.url, &dst)?;
        }
    }

    // Compare against the previous pull to detect changes.
    let mut changed: Vec<String> = Vec::new();
    let mut newest: BTreeMap<String, ResourceStatus> = BTreeMap::new();
    for (res, filename, size, hash) in maybe_new.values() {
        let slug = manifest::slugify(&res.name);
        let old = manifest.resources.get(&slug);
        if old.is_none_or(|o| o.sha256 != *hash) {
            changed.push(slug.clone());
        }
        newest.insert(
            slug.clone(),
            ResourceStatus::from_resource(res, &slug, filename, hash.clone(), *size),
        );
    }

    // Drop resources that existed before but are absent from this pull.
    for slug in manifest.resources.keys() {
        if !newest.contains_key(slug) {
            eprintln!("note: resource '{slug}' no longer present in the catalogue");
        }
    }

    // Create a snapshot only when something actually changed.
    let new_version: Option<VersionRecord> = if changed.is_empty() && manifest.latest_version > 0 {
        None
    } else {
        let ts = Utc::now().to_rfc3339();
        let short_hash = overall_short_hash(newest.values().map(|s| &s.sha256));
        let dir_name = manifest::snapshot_dir_name(manifest.latest_version + 1, &ts, &short_hash);
        let snap = layout.versions.join(&dir_name);
        fs::create_dir_all(&snap)?;

        let mut sha256_per_resource = BTreeMap::new();
        for status in newest.values() {
            let src = layout.raw.join(&status.filename);
            let dst = snap.join(&status.filename);
            fs::copy(&src, &dst)?;
            sha256_per_resource.insert(status.slug.clone(), status.sha256.clone());
        }
        Some(VersionRecord {
            version: manifest.latest_version + 1,
            timestamp: ts,
            dir: dir_name,
            changed: changed.clone(),
            sha256_per_resource,
        })
    };

    let total_bytes: u64 = newest.values().map(|s| s.size).sum();

    if let Some(record) = &new_version {
        for status in newest.values_mut() {
            status.seen_in_version = record.version;
        }
        manifest.resources = newest;
        manifest.latest_version = record.version;
        manifest.versions.push(record.clone());
    } else {
        // Refresh mutable stamps/sizes even when content is unchanged.
        for (slug, status) in newest {
            if let Some(prev) = manifest.resources.get_mut(&slug) {
                prev.name = status.name;
                prev.url = status.url;
                prev.last_modified = status.last_modified.clone();
                prev.size = status.size;
                prev.seen_in_version = manifest.latest_version;
            }
        }
    }

    manifest::save(data_dir, &manifest).context("save manifest")?;

    Ok(PullReport {
        resource_count: maybe_new.len(),
        changed,
        new_version,
        total_bytes,
    })
}

/// Stable 8-hex-char digest across the sorted per-resource hashes of a pull.
fn overall_short_hash<'a>(hashes: impl Iterator<Item = &'a String>) -> String {
    let mut parts: Vec<&String> = hashes.collect();
    parts.sort();
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())[..8].to_string()
}
