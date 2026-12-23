//! SHA-256 checked update transport. Application lifecycle and installation
//! stay in updater.rs.
use futures_util::{Stream, StreamExt};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fmt, time::Duration};
use url::Url;

// Both x64 and ARM64 release installers fit comfortably below 512 MiB.
const MAX_INSTALLER_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    MissingChecksum,
    ChecksumMismatch,
    ReleaseNotFound,
    /// A prerelease in the manifest of a channel without them: the source
    /// sent the beta channel's.
    Prerelease,
    Reqwest(reqwest::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reqwest(error) => write!(f, "{error}"),
            Self::ReleaseNotFound | Self::Prerelease => {
                f.write_str(&revo_core::tr!("updater.notFound"))
            }
            Self::MissingChecksum | Self::ChecksumMismatch => {
                f.write_str(&revo_core::tr!("updater.signatureFailed"))
            }
        }
    }
}
impl std::error::Error for Error {}
impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Reqwest(error)
    }
}

#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub date: Option<time::OffsetDateTime>,
    pub sha256: String,
    pub download_url: Url,
    pub raw_json: Value,
    pub timeout: Option<Duration>,
}

/// A manifest's entry for one platform: the installer's address and checksum.
pub(crate) struct PlatformEntry {
    pub(crate) sha256: String,
    pub(crate) url: Url,
}

impl PlatformEntry {
    pub(crate) fn read(platform: &Value) -> Result<Self, Error> {
        let sha256 = platform["sha256"]
            .as_str()
            .filter(|value| valid_sha256(value))
            .ok_or(Error::MissingChecksum)?
            .to_owned();
        let url = Url::parse(platform["url"].as_str().ok_or(Error::ReleaseNotFound)?)
            .map_err(|_| Error::ReleaseNotFound)?;
        if url.scheme() != "https" || !is_github_host(url.host_str().unwrap_or_default()) {
            return Err(Error::ReleaseNotFound);
        }
        Ok(Self { sha256, url })
    }
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn verify_sha256(data: &[u8], expected: &str) -> bool {
    valid_sha256(expected) && sha256_hex(data) == expected
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;

    let digest = Sha256::digest(data);
    let mut output = String::with_capacity(64);
    for byte in digest {
        write!(&mut output, "{byte:02x}").expect("writing to a String cannot fail");
    }
    output
}

fn is_github_host(host: &str) -> bool {
    host == "github.com"
        || host == "api.github.com"
        || host == "githubusercontent.com"
        || host.ends_with(".githubusercontent.com")
}

fn client(timeout: Duration) -> Result<reqwest::Client, Error> {
    // Feeds and installers are https; a redirect must not drop to plain http.
    Ok(reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("GitHub redirect limit");
            }
            let host = attempt.url().host_str().unwrap_or_default();
            if attempt.url().scheme() == "https" && is_github_host(host) {
                attempt.follow()
            } else {
                attempt.error("update redirect left GitHub")
            }
        }))
        .timeout(timeout)
        .user_agent(concat!("REVO/", env!("CARGO_PKG_VERSION")))
        .build()?)
}
/// The most of a manifest that is read; installed copies since 0.1 stop there.
const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;

/// Whether the source answered that it has no such file (HTTP 404), as for
/// the split manifest of a release before it.
pub fn not_found(error: &Error) -> bool {
    matches!(error, Error::Reqwest(e) if e.status() == Some(reqwest::StatusCode::NOT_FOUND))
}

/// The body at `url`, up to `limit` bytes; `None` for an empty answer (204).
pub async fn fetch(url: Url, timeout: Duration, limit: usize) -> Result<Option<Vec<u8>>, Error> {
    if url.scheme() != "https" || !is_github_host(url.host_str().unwrap_or_default()) {
        return Err(Error::ReleaseNotFound);
    }
    let response = client(timeout)?.get(url).send().await?;
    if response.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    let total = response.content_length();
    read_installer(total, response.bytes_stream(), limit, |_, _| {})
        .await
        .map(Some)
}

/// The release `endpoint`'s manifest offers, if newer than this copy.
/// `prereleases`: whether the channel takes them (beta).
pub async fn check(
    endpoint: Url,
    timeout: Duration,
    prereleases: bool,
) -> Result<Option<Update>, Error> {
    let Some(bytes) = fetch(endpoint, timeout, MAX_MANIFEST_BYTES).await? else {
        return Ok(None);
    };
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| Error::ReleaseNotFound)?;
    let installed = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("package version");
    parse_release(raw, &installed, prereleases)
}
fn parse_release(
    raw: Value,
    installed: &semver::Version,
    prereleases: bool,
) -> Result<Option<Update>, Error> {
    let version = raw["version"]
        .as_str()
        .ok_or(Error::ReleaseNotFound)?
        .trim_start_matches('v')
        .to_owned();
    let remote = semver::Version::parse(&version).map_err(|_| Error::ReleaseNotFound)?;
    // Whatever its version: a manifest sent for the wrong channel says
    // nothing about this one's releases, while nothing newer would end the
    // check here and withdraw a kept installer.
    if !prereleases && !remote.pre.is_empty() {
        return Err(Error::Prerelease);
    }
    if remote <= *installed {
        return Ok(None);
    }
    let platforms = raw.get("platforms").ok_or(Error::ReleaseNotFound)?;
    let platform = crate::platform::update_targets()
        .iter()
        .find_map(|target| platforms.get(target))
        .ok_or(Error::ReleaseNotFound)?;
    let entry = PlatformEntry::read(platform)?;
    let date = raw["pub_date"].as_str().and_then(|s| {
        time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
    });
    Ok(Some(Update {
        version,
        date,
        sha256: entry.sha256,
        download_url: entry.url,
        raw_json: raw,
        timeout: None,
    }))
}
/// Reads a body of at most `limit` bytes, refusing a larger advertised
/// length before reading and a larger body before reporting the chunk.
async fn read_installer<B: AsRef<[u8]>>(
    total: Option<u64>,
    mut stream: impl Stream<Item = Result<B, reqwest::Error>> + Unpin,
    limit: usize,
    mut progress: impl FnMut(usize, Option<u64>),
) -> Result<Vec<u8>, Error> {
    if total.is_some_and(|length| length > limit as u64) {
        return Err(Error::ReleaseNotFound);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        let chunk = chunk.as_ref();
        if chunk.len() > limit - bytes.len() {
            return Err(Error::ReleaseNotFound);
        }
        bytes
            .try_reserve(chunk.len())
            .map_err(|_| Error::ReleaseNotFound)?;
        bytes.extend_from_slice(chunk);
        progress(chunk.len(), total);
    }
    Ok(bytes)
}

impl Update {
    pub async fn download(
        &self,
        progress: impl FnMut(usize, Option<u64>),
        finished: impl FnOnce(),
    ) -> Result<Vec<u8>, Error> {
        let response = client(self.timeout.unwrap_or(Duration::from_secs(300)))?
            .get(self.download_url.clone())
            .send()
            .await?
            .error_for_status()?;
        let total = response.content_length();
        let bytes = read_installer(
            total,
            response.bytes_stream(),
            MAX_INSTALLER_BYTES,
            progress,
        )
        .await?;
        if !verify_sha256(&bytes, &self.sha256) {
            return Err(Error::ChecksumMismatch);
        }
        finished();
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_installer_length_is_rejected_before_reading_the_body() {
        let mut polled = false;
        let stream = futures_util::stream::iter([Ok([1u8])]).inspect(|_| polled = true);
        let result = smol::block_on(read_installer(
            Some(MAX_INSTALLER_BYTES as u64 + 1),
            stream,
            MAX_INSTALLER_BYTES,
            |_, _| {},
        ));
        assert!(matches!(result, Err(Error::ReleaseNotFound)));
        assert!(!polled);
    }

    #[test]
    fn streamed_installer_enforces_the_limit_before_reporting_a_chunk() {
        for total in [None, Some(2)] {
            let chunks = [Ok([1, 2]), Ok([3, 4]), Ok([5, 6])];
            let mut progress = Vec::new();
            let result = smol::block_on(read_installer(
                total,
                futures_util::stream::iter(chunks),
                4,
                |size, advertised| progress.push((size, advertised)),
            ));
            assert!(matches!(result, Err(Error::ReleaseNotFound)));
            assert_eq!(progress, [(2, total), (2, total)]);
        }
        let chunks = futures_util::stream::iter([Ok([1, 2]), Ok([3, 4])]);
        let bytes = smol::block_on(read_installer(Some(4), chunks, 4, |_, _| {})).unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);
    }

    /// This copy's version, as `check` reads it.
    fn installed() -> semver::Version {
        semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    }

    #[test]
    fn a_manifest_without_a_sha256_checksum_cannot_be_offered() {
        // This machine's own platform: on ARM64 an x86_64 entry is no release at all.
        let [platform, _] = crate::platform::update_targets();
        assert!(matches!(
            parse_release(
                serde_json::json!({"version":"999.0.0","platforms":{platform:{"url":"https://github.com/rafathamed/REVO-TASK-MANAGER/releases/download/v999.0.0/REVO_999.0.0_x64-setup.exe"}}}),
                &installed(),
                false
            ),
            Err(Error::MissingChecksum)
        ));
    }

    /// The stable channel's manifest naming a prerelease came for the beta
    /// channel: it fails the source whether that prerelease is below, equal
    /// to or above this copy, never meaning nothing newer. Releases count by
    /// version alone, and the beta channel takes prereleases.
    #[test]
    fn a_prerelease_fails_the_stable_channel_whatever_its_version() {
        let [platform, _] = crate::platform::update_targets();
        let installed = semver::Version::parse("1.2.0-beta.2").unwrap();
        let parse = |version: &str, prereleases: bool| {
            parse_release(
                serde_json::json!({
                    "version": version,
                    "platforms": {
                        &platform: {
                            "url": "https://github.com/rafathamed/REVO-TASK-MANAGER/releases/download/v999.0.0/REVO_999.0.0_x64-setup.exe",
                            "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                        }
                    }
                }),
                &installed,
                prereleases,
            )
        };
        let (stable, beta) = (false, true);
        for version in ["1.2.0-beta.1", "1.2.0-beta.2", "1.2.0-beta.3"] {
            assert!(
                matches!(parse(version, stable), Err(Error::Prerelease)),
                "{version}"
            );
        }
        assert!(matches!(parse("1.2.0-beta.2", beta), Ok(None)));
        let offered = parse("1.2.0-beta.3", beta).unwrap().unwrap();
        assert_eq!(offered.version, "1.2.0-beta.3");
        for prereleases in [stable, beta] {
            assert!(matches!(parse("1.1.0", prereleases), Ok(None)));
            assert_eq!(
                parse("1.2.0", prereleases).unwrap().unwrap().version,
                "1.2.0"
            );
        }
    }
    #[test]
    fn sha256_checksum_is_read_from_the_platform_entry() {
        let [platform, _] = crate::platform::update_targets();
        let found = parse_release(
            serde_json::json!({
                "version": "999.0.0",
                "platforms": {
                    &platform: {
                        "url": "https://github.com/rafathamed/REVO-TASK-MANAGER/releases/download/v999.0.0/REVO_999.0.0_x64-setup.exe",
                        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    }
                }
            }),
            &installed(),
            false,
        ).unwrap().unwrap();
        assert_eq!(found.sha256, "a".repeat(64));
    }

    #[test]
    fn sha256_verification_rejects_modified_data_and_malformed_hashes() {
        let expected = sha256_hex(b"installer bytes");
        assert!(verify_sha256(b"installer bytes", &expected));
        assert!(!verify_sha256(b"modified bytes", &expected));
        assert!(!verify_sha256(b"installer bytes", "not-a-hash"));
        assert!(!verify_sha256(b"installer bytes", &"A".repeat(64)));
    }
    #[test]
    fn unsafe_download_schemes_are_rejected() {
        let [platform, _] = crate::platform::update_targets();
        for scheme in ["http", "file", "javascript"] {
            assert!(
                parse_release(
                    serde_json::json!({
                        "version": "999.0.0",
                        "platforms": {
                            &platform: {
                                "url": format!("{scheme}://example.invalid/update"),
                                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                            }
                        }
                    }),
                    &installed(),
                    false
                )
                .is_err()
            );
        }
    }
}

#[cfg(test)]
mod revo_network_policy_tests {
    use super::is_github_host;

    #[test]
    fn update_hosts_are_restricted_to_github() {
        for host in [
            "github.com",
            "api.github.com",
            "release-assets.githubusercontent.com",
            "objects.githubusercontent.com",
        ] {
            assert!(is_github_host(host), "{host}");
        }
        for host in [
            "example.com",
            "gh-proxy.com",
            "argustask.com",
            "evilgithub.com",
        ] {
            assert!(!is_github_host(host), "{host}");
        }
    }
}
