//! The optional update check: the app's only network call, made only when the user turns it on
//! or presses "Check now". It asks GitHub for the latest release's version number and sends
//! nothing about the user or their files (the request carries a generic User-Agent). Installing
//! stays manual: the UI links to the release page.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

const REPOSITORY: &str = "itsmekaeiron/pictotoy";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    /// The latest published version, without a leading "v".
    pub latest: String,
    pub newer: bool,
    /// The release page to download from.
    pub url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// Version numbers as numbers: "v1.10.0" > "1.9.2". Pre-release suffixes are ignored.
fn parse(version: &str) -> Vec<u64> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn is_newer(latest: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse(latest), parse(current));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a > b
}

pub fn check(current: &str) -> Result<UpdateInfo> {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Pictotoy-update-check")
        .build()
        .into();
    let unreachable = |e: ureq::Error| match e {
        ureq::Error::StatusCode(404) => Error::Update("No release has been published yet.".into()),
        ureq::Error::StatusCode(code) => Error::Update(format!("GitHub answered with status {code}.")),
        e => Error::Update(format!("GitHub couldn't be reached ({e}).")),
    };
    let release: Release = agent
        .get(format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(unreachable)?
        .body_mut()
        .read_json()
        .map_err(|e| Error::Update(format!("GitHub's answer couldn't be read ({e}).")))?;
    let latest = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    Ok(UpdateInfo { newer: is_newer(&latest, current), current: current.to_string(), latest, url: release.html_url })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1", "0.1.0"));
        assert!(!is_newer("0.1.0-beta.2", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }
}
