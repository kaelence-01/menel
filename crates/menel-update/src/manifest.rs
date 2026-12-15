use serde::{Deserialize, Serialize};

use crate::version::Version;
use crate::{REPO, UpdateError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub tag: String,
    pub protocol: u16,
    pub assets: Vec<Asset>,
    /// Short lines taken from the release card; absent in manifests older than ADR-0017.
    #[serde(default)]
    pub summary: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub platform: String,
    pub name: String,
    pub sha256: String,
    /// Bytes.
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub protocol: u16,
    pub asset: Asset,
    /// `https://github.com/kaelence-01/menel/releases/download/{tag}/{asset.name}`
    pub archive_url: String,
    /// `https://github.com/kaelence-01/menel/releases/tag/{tag}`
    pub notes_url: String,
    /// At most [`MAX_SUMMARY_LINES`] trimmed, non-empty lines; empty when the manifest has none.
    pub summary: Vec<String>,
}

/// Most summary lines a [`Release`] keeps.
pub const MAX_SUMMARY_LINES: usize = 5;

impl Release {
    /// True when the release speaks another IPC protocol, so the running host must be stopped.
    pub fn restarts_host(&self) -> bool {
        self.protocol != menel_ipc::PROTOCOL_VERSION
    }
}

pub fn parse_manifest(json: &str) -> Result<Manifest, UpdateError> {
    serde_json::from_str(json).map_err(|e| UpdateError::BadManifest(e.to_string()))
}

/// "windows-x86_64" for ("windows", "x86_64").
pub fn platform_key(os: &str, arch: &str) -> String {
    format!("{os}-{arch}")
}

pub fn this_platform() -> String {
    platform_key(std::env::consts::OS, std::env::consts::ARCH)
}

/// Pure decision. `Ok(None)`: manifest version <= `current`, or no asset for `platform`.
pub fn release_from(
    m: &Manifest,
    current: Version,
    platform: &str,
) -> Result<Option<Release>, UpdateError> {
    let bad = |msg: String| UpdateError::BadManifest(msg);
    let version = Version::parse(&m.version)
        .ok_or_else(|| bad(format!("unparsable version {:?}", m.version)))?;
    if m.tag != format!("v{}", m.version) {
        return Err(bad(format!(
            "tag {:?} does not match version {:?}",
            m.tag, m.version
        )));
    }
    if version <= current {
        return Ok(None);
    }
    let Some(asset) = m.assets.iter().find(|a| a.platform == platform) else {
        return Ok(None);
    };
    let name = &asset.name;
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return Err(bad(format!("invalid asset name {name:?}")));
    }
    if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad(format!("invalid sha256 for {}", asset.name)));
    }
    Ok(Some(Release {
        version,
        tag: m.tag.clone(),
        protocol: m.protocol,
        archive_url: format!(
            "https://github.com/{REPO}/releases/download/{}/{}",
            m.tag, asset.name
        ),
        notes_url: format!("https://github.com/{REPO}/releases/tag/{}", m.tag),
        asset: asset.clone(),
        summary: m
            .summary
            .iter()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .take(MAX_SUMMARY_LINES)
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(version: &str, tag: &str, sha: &str) -> Manifest {
        Manifest {
            version: version.into(),
            tag: tag.into(),
            protocol: menel_ipc::PROTOCOL_VERSION,
            assets: vec![Asset {
                platform: "windows-x86_64".into(),
                name: "menel-v0.2.0-windows-x64.zip".into(),
                sha256: sha.into(),
                size: 10,
            }],
            summary: Vec::new(),
        }
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn parses_manifest() {
        let json = format!(
            r#"{{"version":"0.2.0","tag":"v0.2.0","protocol":2,"assets":[{{"platform":"windows-x86_64","name":"a.zip","sha256":"{SHA}","size":5}}]}}"#
        );
        let m = parse_manifest(&json).unwrap();
        assert_eq!(m.protocol, 2);
        assert_eq!(m.assets[0].size, 5);
        assert!(matches!(
            parse_manifest("{not json"),
            Err(UpdateError::BadManifest(_))
        ));
    }

    #[test]
    fn summary_is_optional_in_the_manifest() {
        let json = format!(
            r#"{{"version":"0.2.0","tag":"v0.2.0","protocol":2,"assets":[{{"platform":"windows-x86_64","name":"a.zip","sha256":"{SHA}","size":5}}]}}"#
        );
        assert!(parse_manifest(&json).unwrap().summary.is_empty());
        let with = json.replace(r#""protocol":2"#, r#""protocol":2,"summary":["a","b"]"#);
        assert_eq!(parse_manifest(&with).unwrap().summary, ["a", "b"]);
    }

    #[test]
    fn release_summary_is_capped_trimmed_and_without_blanks() {
        let mut m = manifest("0.2.0", "v0.2.0", SHA);
        m.summary = ["  one ", "", "two", "   ", "three", "four", "five", "six"]
            .map(String::from)
            .to_vec();
        let r = release_from(&m, v("0.1.0"), "windows-x86_64")
            .unwrap()
            .unwrap();
        assert_eq!(r.summary, ["one", "two", "three", "four", "five"]);
        m.summary = (1..=9).map(|i| format!("l{i}")).collect();
        let r = release_from(&m, v("0.1.0"), "windows-x86_64")
            .unwrap()
            .unwrap();
        assert_eq!(r.summary, ["l1", "l2", "l3", "l4", "l5"]);
    }

    #[test]
    fn newer_release_has_exact_urls() {
        let m = manifest("0.2.0", "v0.2.0", SHA);
        let r = release_from(&m, v("0.1.0"), "windows-x86_64")
            .unwrap()
            .unwrap();
        assert_eq!(r.version, v("0.2.0"));
        assert_eq!(
            r.archive_url,
            "https://github.com/kaelence-01/menel/releases/download/v0.2.0/menel-v0.2.0-windows-x64.zip"
        );
        assert_eq!(
            r.notes_url,
            "https://github.com/kaelence-01/menel/releases/tag/v0.2.0"
        );
    }

    #[test]
    fn same_or_older_is_none() {
        let m = manifest("0.2.0", "v0.2.0", SHA);
        assert_eq!(release_from(&m, v("0.2.0"), "windows-x86_64"), Ok(None));
        assert_eq!(release_from(&m, v("0.3.0"), "windows-x86_64"), Ok(None));
    }

    #[test]
    fn other_platform_is_none() {
        let m = manifest("0.2.0", "v0.2.0", SHA);
        assert_eq!(release_from(&m, v("0.1.0"), "linux-x86_64"), Ok(None));
    }

    #[test]
    fn rejects_bad_tag_version_and_sha() {
        let cur = v("0.1.0");
        let p = "windows-x86_64";
        let bad_tag = manifest("0.2.0", "v0.3.0", SHA);
        assert!(matches!(
            release_from(&bad_tag, cur, p),
            Err(UpdateError::BadManifest(_))
        ));
        let no_v = manifest("0.2.0", "0.2.0", SHA);
        assert!(matches!(
            release_from(&no_v, cur, p),
            Err(UpdateError::BadManifest(_))
        ));
        let bad_version = manifest("0.2", "v0.2", SHA);
        assert!(matches!(
            release_from(&bad_version, cur, p),
            Err(UpdateError::BadManifest(_))
        ));
        for sha in ["abc", &"g".repeat(64)] {
            let m = manifest("0.2.0", "v0.2.0", sha);
            assert!(matches!(
                release_from(&m, cur, p),
                Err(UpdateError::BadManifest(_))
            ));
        }
    }

    #[test]
    fn rejects_unsafe_asset_names() {
        for name in ["../x.zip", "a/b.zip", "a\\b.zip", "", ".."] {
            let mut m = manifest("0.2.0", "v0.2.0", SHA);
            m.assets[0].name = name.into();
            assert!(
                matches!(
                    release_from(&m, v("0.1.0"), "windows-x86_64"),
                    Err(UpdateError::BadManifest(_))
                ),
                "{name:?}"
            );
        }
    }

    #[test]
    fn restarts_host_follows_protocol() {
        let m = manifest("0.2.0", "v0.2.0", SHA);
        let mut r = release_from(&m, v("0.1.0"), "windows-x86_64")
            .unwrap()
            .unwrap();
        assert!(!r.restarts_host());
        r.protocol = menel_ipc::PROTOCOL_VERSION.wrapping_add(1);
        assert!(r.restarts_host());
    }

    #[test]
    fn platform_keys() {
        assert_eq!(platform_key("windows", "x86_64"), "windows-x86_64");
    }
}
