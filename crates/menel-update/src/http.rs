use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::manifest::{Release, parse_manifest, release_from, this_platform};
use crate::version::Version;
use crate::{CURRENT, MANIFEST_NAME, REPO, UpdateError, io_err};

const MANIFEST_LIMIT: u64 = 64 * 1024;
/// Bytes between two progress callbacks.
const PROGRESS_STEP: u64 = 256 * 1024;

/// `native-tls` with the platform's certificate store, so TLS-inspecting proxies whose root is
/// installed in the OS keep working (ADR-0010).
fn agent(global_timeout: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let builder = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)));
    let builder = match global_timeout {
        Some(t) => builder.timeout_global(Some(t)),
        None => builder.timeout_recv_response(Some(Duration::from_secs(30))),
    };
    builder.build().into()
}

fn get(agent: &ureq::Agent, url: &str) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
    agent
        .get(url)
        .header("User-Agent", format!("menel/{CURRENT}"))
        .call()
        .map_err(|e| UpdateError::Network(e.to_string()))
}

pub fn manifest_url() -> String {
    format!("https://github.com/{REPO}/releases/latest/download/{MANIFEST_NAME}")
}

/// Blocking; one HTTPS request. `Ok(None)` also when no release is published yet (HTTP 404).
pub fn check() -> Result<Option<Release>, UpdateError> {
    let agent = agent(Some(Duration::from_secs(20)));
    let mut resp = get(&agent, &manifest_url())?;
    match resp.status().as_u16() {
        404 => return Ok(None),
        200 => {}
        code => return Err(UpdateError::Network(format!("HTTP {code}"))),
    }
    let body = resp
        .body_mut()
        .with_config()
        .limit(MANIFEST_LIMIT)
        .read_to_string()
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    release_from(
        &parse_manifest(&body)?,
        Version::current(),
        &this_platform(),
    )
}

/// Downloads the archive into `dir/<asset.name>` through a `<name>.part` file renamed at the end,
/// then runs [`verify`]. `progress(done, total)` is called at least every 256 KiB. Receiving more
/// than `asset.size` bytes is an error. The partial or corrupt file is deleted on any error.
pub fn download(
    release: &Release,
    dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, UpdateError> {
    fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    let dest = dir.join(&release.asset.name);
    let part = dir.join(format!("{}.part", release.asset.name));
    let result = fetch(release, &part, progress).and_then(|()| {
        fs::rename(&part, &dest).map_err(|e| io_err(&dest, e))?;
        verify(&dest, release.asset.size, &release.asset.sha256)
    });
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        let _ = fs::remove_file(&dest);
        return Err(e);
    }
    Ok(dest)
}

fn fetch(
    release: &Release,
    part: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), UpdateError> {
    let total = release.asset.size;
    let agent = agent(None);
    let mut resp = get(&agent, &release.archive_url)?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(UpdateError::Network(format!("HTTP {status}")));
    }
    let mut out = File::create(part).map_err(|e| io_err(part, e))?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let (mut done, mut reported) = (0u64, 0u64);
    progress(0, total);
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > total {
            return Err(UpdateError::Checksum(format!(
                "more than the expected {total} bytes arrived"
            )));
        }
        out.write_all(&buf[..n]).map_err(|e| io_err(part, e))?;
        if done - reported >= PROGRESS_STEP {
            reported = done;
            progress(done, total);
        }
    }
    out.flush().map_err(|e| io_err(part, e))?;
    progress(done, total);
    Ok(())
}

/// `size` in bytes; `sha256` as hex, case-insensitive.
pub fn verify(path: &Path, size: u64, sha256: &str) -> Result<(), UpdateError> {
    let mut file = File::open(path).map_err(|e| io_err(path, e))?;
    let actual_size = file.metadata().map_err(|e| io_err(path, e))?.len();
    if actual_size != size {
        return Err(UpdateError::Checksum(format!(
            "expected {size} bytes, got {actual_size}"
        )));
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| io_err(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(sha256) {
        return Err(UpdateError::Checksum("SHA-256 does not match".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn hex(data: &[u8]) -> String {
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn verify_accepts_matching_file() {
        let t = TempDir::new();
        let p = t.path().join("a.bin");
        fs::write(&p, b"hello").unwrap();
        let h = hex(b"hello");
        verify(&p, 5, &h).unwrap();
        verify(&p, 5, &h.to_uppercase()).unwrap();
    }

    #[test]
    fn verify_rejects_wrong_size_and_hash() {
        let t = TempDir::new();
        let p = t.path().join("a.bin");
        fs::write(&p, b"hello").unwrap();
        assert!(matches!(
            verify(&p, 6, &hex(b"hello")),
            Err(UpdateError::Checksum(_))
        ));
        assert!(matches!(
            verify(&p, 5, &hex(b"world")),
            Err(UpdateError::Checksum(_))
        ));
    }

    #[test]
    fn manifest_url_is_the_latest_download() {
        assert_eq!(
            manifest_url(),
            "https://github.com/kaelence-01/menel/releases/latest/download/menel-update.json"
        );
    }

    #[test]
    #[ignore = "uses the network"]
    fn check_reaches_github() {
        check().unwrap();
    }
}
