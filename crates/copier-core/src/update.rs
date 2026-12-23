//! "Is there a newer version?" via the GitHub releases API.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// A semantic version `major.minor.patch` (pre-release/build suffixes ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// Parses `1.2.3`, `v1.2.3` or `v1.2.3-beta+build.4`.
    pub fn parse(s: &str) -> Option<Self> {
        let core = s.trim().trim_start_matches(['v', 'V']);
        let core = core.split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let v = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(v)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
}

/// The latest published release.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
    pub published_at: Option<String>,
    /// Downloads (not needed by the UI).
    #[serde(skip)]
    pub assets: Vec<ReleaseAsset>,
}

/// Result of an update check.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub current: String,
    pub latest: Option<ReleaseInfo>,
    pub update_available: bool,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// Parses `GET /repos/{repo}/releases/latest`; drafts and pre-releases are ignored.
pub fn parse_latest_release(json: &str) -> Result<Option<ReleaseInfo>> {
    let r: GithubRelease = serde_json::from_str(json)?;
    if r.draft || r.prerelease {
        return Ok(None);
    }
    let Some(v) = Version::parse(&r.tag_name) else { return Ok(None) };
    Ok(Some(ReleaseInfo { version: v.to_string(), url: r.html_url, notes: r.body.unwrap_or_default(), published_at: r.published_at, assets: r.assets }))
}

/// Compares the running version with the latest release.
pub fn compare(current: &str, latest: Option<ReleaseInfo>) -> UpdateCheck {
    let update_available = match (Version::parse(current), latest.as_ref().and_then(|l| Version::parse(&l.version))) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    };
    UpdateCheck { current: current.to_owned(), latest, update_available }
}

/// Asks GitHub for the latest release of `repo` (`owner/name`) and compares it
/// with `current`. No releases yet counts as "up to date".
pub async fn check(http: &reqwest::Client, repo: &str, current: &str) -> Result<UpdateCheck> {
    let res = http
        .get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(compare(current, None));
    }
    if !res.status().is_success() {
        return Err(Error::Config(format!("update check failed: GitHub answered {}", res.status())));
    }
    Ok(compare(current, parse_latest_release(&res.text().await?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(Version::parse("1.2.3"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("v0.10.0"), Some(Version(0, 10, 0)));
        assert_eq!(Version::parse("v1.2.3-beta.1+build.7"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("1.2"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert_eq!(Version::parse("latest"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
    }

    #[test]
    fn parses_github_release_payload() {
        let json = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/o/r/releases/tag/v0.2.0","body":"- Pending orders","published_at":"2026-12-21T10:00:00Z","draft":false,"prerelease":false,"assets":[{"name":"a.zip","browser_download_url":"https://example.com/a.zip","size":3}]}"#;
        let r = parse_latest_release(json).unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.notes.as_str()), ("0.2.0", "- Pending orders"));
        assert_eq!(r.assets, vec![ReleaseAsset { name: "a.zip".into(), url: "https://example.com/a.zip".into() }]);
        let pre = json.replace(r#""prerelease":false"#, r#""prerelease":true"#);
        assert_eq!(parse_latest_release(&pre).unwrap(), None);
        assert!(parse_latest_release("not json").is_err());
    }

    #[test]
    fn compares_current_with_latest() {
        let rel = |v: &str| Some(ReleaseInfo { version: v.into(), url: String::new(), notes: String::new(), published_at: None, assets: Vec::new() });
        assert!(compare("0.1.0", rel("0.2.0")).update_available);
        assert!(!compare("0.2.0", rel("0.2.0")).update_available);
        assert!(!compare("0.3.0", rel("0.2.0")).update_available, "running a newer build than released");
        assert!(!compare("0.1.0", None).update_available);
    }
}
