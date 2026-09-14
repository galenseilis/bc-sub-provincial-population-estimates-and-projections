//! BC Data Catalog (CKAN) API access.
//!
//! The catalogue mirrors the CKAN API, so we can enumerate package resources
//! without hard-coding download URLs: `package_show` returns each resource's
//! direct download `url` plus its `last_modified` stamp.

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;

pub const PACKAGE_SHOW_URL: &str =
    "https://catalogue.data.gov.bc.ca/api/3/action/package_show?id=bc-sub-provincial-population-estimates-and-projections";
pub const AGENT_USER_AGENT: &str = concat!("bc-pop/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Deserialize)]
struct PackageResponse {
    success: bool,
    result: Option<Package>,
}

#[derive(Debug, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub metadata_modified: String,
    /// Resources are listed in display (position) order.
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Resource {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub format: String,
    pub url: String,
    #[serde(default)]
    pub last_modified: Option<String>,
}

impl Resource {
    /// True if this resource is tabular data we should pull as a dataset.
    pub fn is_data(&self) -> bool {
        self.format.eq_ignore_ascii_case("csv")
    }
}

/// Fetch and parse the catalogue package metadata for the population dataset.
pub fn fetch_package() -> Result<Package> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(60))
        .user_agent(AGENT_USER_AGENT)
        .build();
    let body = agent
        .get(PACKAGE_SHOW_URL)
        .call()
        .context("GET package_show")?
        .into_string()
        .context("read package_show body")?;
    let parsed: PackageResponse = serde_json::from_str(&body).context("parse package_show JSON")?;
    if !parsed.success {
        return Err(anyhow!("package_show reported success=false"));
    }
    parsed
        .result
        .ok_or_else(|| anyhow!("package_show returned no result"))
}
