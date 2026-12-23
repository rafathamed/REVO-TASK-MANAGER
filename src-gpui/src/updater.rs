//! In-app updates from GitHub Releases.
//!
//! A background thread checks a minute after start and then daily. It reads
//! release metadata and may fetch a small language-specific release-notes JSON
//! file when the manifest lists one; the installer is downloaded only after
//! the user explicitly asks. The release manifest carries the installer's SHA-256
//! checksum, which REVO verifies against the downloaded bytes before marking
//! the installer ready. Installing remains a separate user action.
//!
//! The release notes the update dialog shows may retain their legacy
//! signatures; those checks do not gate the SHA-256-verified installer. From
//! 0.9.0 the checks read `latest-v2.json` (`beta-v2.json`), which can list
//! notes by language instead of carrying them: once a newer release is found,
//! the file of the interface's language (`release-notes.<locale>.json`) is
//! downloaded from that release. Earlier copies still use `latest.json`
//! and carry smaller note payloads.
//!
//! A downloaded installer is kept in the app's local data folder together
//! with what the dialog shows about it, so it survives a restart. It is
//! checked again when REVO starts and right before it runs, and removed once
//! its version is installed.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::native_runtime::{Host, HostEvent, Url};
use crate::update_signature::{SIGNATURE, Signatures, TrustedKeys, verify_update};
use crate::update_state::{Inner, Ready};
pub use crate::update_state::{InstallError, ReleaseEntry, UpdatePhase, UpdateStatus, Updates};
use crate::update_transport::{Error, Update};
use revo_core::tr;
use revo_update_signature::{Arch, Artifact};
use serde::{Deserialize, Serialize};

use crate::settings::{UpdateChannel, UpdateRoute};

/// The upstream repository and its official release distribution hosts.
pub(crate) const REPO: &str = "https://github.com/rafathamed/REVO-TASK-MANAGER";
const OFFICIAL_FEEDS: &str =
    "https://github.com/rafathamed/REVO-TASK-MANAGER/releases/latest/download";
const OFFICIAL_DOWNLOADS: &str =
    "https://github.com/rafathamed/REVO-TASK-MANAGER/releases/download";
/// Public GitHub proxies that served release downloads byte for byte when
/// they were picked (2026-10). They come and go; users can enter their own.
pub use revo_app::config::PROXY_PRESETS;
/// Passed to the app the installer relaunches.
pub const UPDATED_ARG: &str = "--updated";
/// Left by an update started while the window was hidden: the relaunched app
/// stays in the tray.
const RELAUNCH_HIDDEN: &str = "relaunch-hidden";
/// The kept installer and what is known about it, in the app's local data folder.
const UPDATES_DIR: &str = "updates";
const PENDING: &str = "pending.json";

const FIRST_CHECK: Duration = Duration::from_secs(60);

/// Whether a check the user did not ask for may run: the daily one, or one
/// after a channel change. Only once the user has been through onboarding at
/// least once (finished or skipped) and left automatic checks on. Any
/// finished onboarding counts, not only the current version: a later
/// onboarding version must not stop the checks of a user who stays in the
/// tray and does not open the window to see it. "Check now" does not use
/// this, so it still runs during onboarding and with automatic checks off.
pub(crate) fn unasked_checks_allowed(update_check: bool, onboarding_completed: u32) -> bool {
    update_check && onboarding_completed > 0
}

/// A background check runs when checks unasked for may, and its time has come.
fn background_check_due(
    update_check: bool,
    onboarding_completed: u32,
    now_ms: i64,
    next_check_ms: i64,
) -> bool {
    unasked_checks_allowed(update_check, onboarding_completed) && now_ms >= next_check_ms
}

const TICK: Duration = Duration::from_secs(3600);
const CHECK_EVERY_MS: i64 = 24 * 3600 * 1000;
const RETRY_AFTER_MS: i64 = 6 * 3600 * 1000;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Bounds on the release notes: as a manifest carries them (the manifest
/// itself stays within 2 MiB) or as a language's file holds them. Copies
/// before 0.9 take 512 KiB at most, which latest.json keeps to.
const MAX_NOTES_BYTES: usize = 4 * 1024 * 1024;
/// A language's file holds the notes as text in JSON, with their signatures.
pub(crate) const MAX_NOTES_FILE_BYTES: usize = 2 * MAX_NOTES_BYTES;
const NOTES_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RELEASES: usize = 50;

/// Release notes as a manifest carries them (`revo` in latest.json) or a
/// language's file holds them (`release-notes.<locale>.json`): the exact
/// text that was signed, and its signatures.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SignedNotes {
    release_notes: String,
    signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pq_signature: Option<String>,
}

#[derive(Deserialize)]
struct NotesPayload {
    version: String,
    /// The language of a language's file, whose entries are in it already;
    /// the notes a manifest carries have none.
    #[serde(default)]
    locale: Option<String>,
    releases: Vec<ReleaseEntry>,
}

/// The notes of a language's file last taken up, so that the daily check of
/// a release still offered does not download them again.
struct SplitNotes {
    version: String,
    locale: String,
    /// The languages the release has files for (the manifest's `notes`), to
    /// download another one when the interface language changes.
    listed: Vec<String>,
    signed: SignedNotes,
    releases: Vec<ReleaseEntry>,
}
static SPLIT_NOTES: Mutex<Option<SplitNotes>> = Mutex::new(None);

/// A downloaded installer kept for later, saved as `pending.json`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    version: String,
    channel: UpdateChannel,
    /// The installer's file name in the updates folder.
    file: String,
    sha256: String,
    date: Option<i64>,
    signed_notes: Option<SignedNotes>,
    source: Option<String>,
    /// When `signed_notes` came from a language's file: the languages the
    /// release has files for. Records before 0.9 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notes_locales: Option<Vec<String>>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// What this machine's installer is signed as.
const INSTALLER: Artifact = Artifact::Installer(Arch::current());

/// Whether this image is a portable download rather than the installation:
/// the installed revo.exe, or a copy made from it (an administrator start's,
/// or the Task Manager replacement's), neither of which has the uninstaller
/// beside it. A portable download stays portable wherever it runs, even beside
/// another installation's uninstaller, and so does the Task Manager copy of
/// one when REVO is not installed.
fn is_portable(id: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return true;
    };
    let installed = crate::autostart::installed(revo_app::config::product_name());
    let admin_source = revo_service::admin::is_copy(&exe, id)
        .then(|| revo_service::admin::source(id))
        .flatten();
    !installed_image(
        &exe,
        installed.as_deref(),
        admin_source.as_deref(),
        revo_service::taskmgr::is_interface_copy(&exe),
    )
}

/// `exe` is the installed image, an administrator copy of it, or a Task
/// Manager interface copy while REVO is installed. A portable download sets
/// the replacement up too: with no installation, the copy is the portable
/// download's, and its installer would put a second REVO in Program Files
/// while the portable download stays as it was.
fn installed_image(
    exe: &Path,
    installed: Option<&Path>,
    admin_source: Option<&Path>,
    task_manager_copy: bool,
) -> bool {
    let same = |a: &Path, b: &Path| {
        let full = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        full(a)
            .to_string_lossy()
            .eq_ignore_ascii_case(&full(b).to_string_lossy())
    };
    installed.is_some_and(|installed| {
        task_manager_copy
            || same(exe, installed)
            || admin_source.is_some_and(|source| same(source, installed))
    })
}

/// Read-only package check, before single-instance routing or a window.
/// Exit 0 means an installed image, 1 a portable one.
pub fn run_mode() -> Option<i32> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    args.first()
        .is_some_and(|a| a == "--revo-updater-check")
        .then(|| {
            if args.len() == 1 {
                i32::from(is_portable(revo_app::config::identifier()))
            } else {
                87
            }
        })
}

/// The updates of this run, and whether they are checked for (`start`).
/// `settings_unread`: the saved settings could not be read at start
/// (`SettingsStore::unread`).
pub fn init_updates(identifier: &str, settings_unread: bool) -> (Updates, bool) {
    let portable = is_portable(identifier);
    let disabled = disabled_reason(cfg!(debug_assertions), settings_unread);
    let status = UpdateStatus {
        state: if disabled.is_some() {
            UpdatePhase::Disabled
        } else {
            UpdatePhase::Idle
        },
        error: disabled.clone(),
        portable,
        ..Default::default()
    };
    // Only an installation that checks for updates has a kept installer to
    // read back first (`start`).
    let restored = tokio::sync::watch::Sender::new(disabled.is_some() || portable);
    (
        Updates(Mutex::new(Inner::new(status)), restored),
        disabled.is_none(),
    )
}

/// Why this run looks for no update, as the updates card says it; None when
/// it does. Settings that could not be read say whether to look, where from
/// and through what: neither the checks nor the restoring of an installer
/// an update kept (`restore`) go by the defaults, but wait for a later
/// start to read them.
fn disabled_reason(dev_build: bool, settings_unread: bool) -> Option<String> {
    if settings_unread {
        Some(tr!("app.settingsUnread"))
    } else if dev_build {
        Some(tr!("updater.devBuild"))
    } else {
        None
    }
}

pub fn start(app: &Host) {
    let portable = app.updates().0.lock().unwrap().status.portable;
    let host = app.clone();
    spawn_worker(
        std::thread::Builder::new().name("revo-updates".into()),
        app.updates(),
        move || {
            let app = host;
            if !portable {
                restore(&app);
                app.updates().1.send_replace(true);
            }
            std::thread::sleep(FIRST_CHECK);
            loop {
                let settings = app.settings().get();
                let next_check = app.updates().0.lock().unwrap().next_check;
                let due = background_check_due(
                    settings.update_check,
                    settings.onboarding,
                    now_ms(),
                    next_check,
                );
                if due {
                    crate::async_runtime::block_on(check(&app));
                }
                std::thread::sleep(TICK);
            }
        },
    );
}

/// Runs `work` on a thread from `builder`. Without that thread nothing reads
/// the installer kept from the last run back (`restore`), so checks must not
/// wait for it (`restored`).
fn spawn_worker(
    builder: std::thread::Builder,
    updates: &Updates,
    work: impl FnOnce() + Send + 'static,
) {
    if builder.spawn(work).is_err() {
        updates.1.send_replace(true);
    }
}

pub fn status(app: &Host) -> UpdateStatus {
    app.updates().0.lock().unwrap().told()
}

fn publish(app: &Host, status: &UpdateStatus) {
    app.emit(HostEvent::UpdateStatus(status.clone()));
    let offered = status
        .version
        .as_deref()
        .filter(|_| matches!(status.state, UpdatePhase::Ready | UpdatePhase::Available));
    crate::shell::set_tray_update(app, offered);
}

fn update_status(app: &Host, f: impl FnOnce(&mut Inner)) {
    let updates = app.updates();
    let status = {
        let mut inner = updates.0.lock().unwrap();
        f(&mut inner);
        inner.told()
    };
    publish(app, &status);
}

/// Applies what a check of `generation` found, unless that no longer applies
/// (`Inner::current`). Returns whether it did.
fn update_found(app: &Host, generation: u64, f: impl FnOnce(&mut Inner)) -> bool {
    let updates = app.updates();
    let status = {
        let mut inner = updates.0.lock().unwrap();
        if !inner.current(generation) {
            return false;
        }
        f(&mut inner);
        inner.told()
    };
    publish(app, &status);
    true
}

/// Forgets a downloaded update, e.g. after switching channels; a check under
/// way drops what it finds, and looks again only if a check is asked for
/// meanwhile (`Inner::begin_check`).
pub fn reset(app: &Host) {
    let mut forgot = false;
    update_status(app, |inner| forgot = inner.reset());
    if forgot {
        discard(app);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ReleaseSource {
    GitHub,
    Official,
    Proxy(String),
}

impl ReleaseSource {
    fn label(&self) -> String {
        match self {
            Self::GitHub => "GitHub".into(),
            Self::Official => "github.com/rafathamed/REVO-TASK-MANAGER".into(),
            Self::Proxy(prefix) => Url::parse(prefix)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_else(|| "proxy".into()),
        }
    }

    /// The manifest of `channel`: the one that lists the notes by language
    /// (`split`, from 0.9.0), or the one that carries them (latest.json),
    /// which every release has.
    fn manifest(&self, channel: UpdateChannel, split: bool) -> Result<Url, String> {
        let file = match (channel, split) {
            (UpdateChannel::Stable, false) => "latest.json",
            (UpdateChannel::Beta, false) => "beta.json",
            (UpdateChannel::Stable, true) => "latest-v2.json",
            (UpdateChannel::Beta, true) => "beta-v2.json",
        };
        match self {
            Self::Official => via(&format!("{OFFICIAL_FEEDS}/{file}"), None),
            Self::GitHub => via(&format!("{REPO}/releases/latest/download/{file}"), None),
            Self::Proxy(prefix) => via(
                &format!("{REPO}/releases/latest/download/{file}"),
                Some(prefix),
            ),
        }
    }

    fn artifact(&self, original: &Url, version: &str) -> Result<Url, String> {
        self.artifact_for(original, version, crate::platform::INSTALLER_ARCH)
    }

    fn artifact_for(&self, original: &Url, version: &str, arch: &str) -> Result<Url, String> {
        let file = file_name_for(version, arch).ok_or_else(|| tr!("updater.invalidVersion"))?;
        let upstream = format!("{REPO}/releases/download/v{version}/{file}");
        let mirror = format!("{OFFICIAL_DOWNLOADS}/v{version}/{file}");
        let github_url = if original.as_str() == mirror {
            upstream.as_str()
        } else {
            original.as_str()
        };
        // A manifest may name only the exact asset generated for this
        // version and architecture in this repository. Do not accept a
        // different GitHub path merely because its host is github.com.
        if github_url != upstream {
            return Err(tr!("updater.addressInvalid"));
        }
        match self {
            // Direct requests go to GitHub alone: another host a manifest
            // names would learn this computer's address.
            Self::GitHub => via(&upstream, None)
                .ok()
                .filter(on_github)
                .ok_or_else(|| tr!("updater.addressInvalid")),
            Self::Proxy(prefix) => via(&upstream, Some(prefix)),
            Self::Official => via(&mirror, None),
        }
    }

    /// Another file of release `version` (a language's notes), by its name:
    /// on GitHub, through the proxy, or on the official mirror.
    fn release_file(&self, version: &str, name: &str) -> Result<Url, String> {
        let plain = |text: &str| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
        };
        if !plain(version) || !plain(name) {
            return Err(tr!("updater.invalidVersion"));
        }
        let upstream = format!("{REPO}/releases/download/v{version}/{name}");
        match self {
            Self::GitHub => via(&upstream, None),
            Self::Proxy(prefix) => via(&upstream, Some(prefix)),
            Self::Official => via(&format!("{OFFICIAL_DOWNLOADS}/v{version}/{name}"), None),
        }
    }
}

fn on_github(url: &Url) -> bool {
    Url::parse(REPO).is_ok_and(|repo| repo.origin() == url.origin())
}

fn sources(_route: UpdateRoute, _proxy: &str) -> Vec<ReleaseSource> {
    // REVO contacts GitHub only; no mirrors, custom proxies or upstream hosts.
    vec![ReleaseSource::GitHub]
}

/// `url`, through the proxy prefix `source` if there is one. A prefix that
/// makes no address was written into the settings by hand: REVO saves only
/// those `normalize_proxy` accepts.
fn via(url: &str, source: Option<&str>) -> Result<Url, String> {
    Url::parse(&format!("{}{url}", source.unwrap_or_default())).map_err(|_| match source {
        Some(_) => tr!("updater.proxyInvalid"),
        None => tr!("updater.addressInvalid"),
    })
}

/// Checks that a proxy prefix is an https URL the GitHub URL can follow.
pub fn normalize_proxy(proxy: &str) -> Result<String, String> {
    let proxy = proxy.trim();
    let url = Url::parse(proxy).map_err(|_| tr!("updater.proxyInvalid"))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(tr!("updater.proxyNotHttps"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(tr!("updater.proxyQuery"));
    }
    Ok(if proxy.ends_with('/') {
        proxy.to_string()
    } else {
        format!("{proxy}/")
    })
}

fn describe(e: &Error) -> String {
    match e {
        Error::ChecksumMismatch | Error::MissingChecksum => {
            tr!(
                "updater.downloadFailed",
                error = "SHA-256 checksum mismatch"
            )
        }
        Error::ReleaseNotFound | Error::Prerelease => tr!("updater.notFound"),
        Error::Reqwest(e) => RequestFailure::of(e).text(),
    }
}

/// What kept a request to a release source from its answer, as far as
/// reqwest tells it: said in the interface's words, never in reqwest's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestFailure {
    Timeout,
    /// The server's name did not resolve.
    Dns,
    /// No connection, a failed TLS handshake included: reqwest tells the
    /// two apart only through the TLS crate's own error type.
    Connect,
    /// The server answered with an error status.
    Status(u16),
    /// The answer broke off or could not be read.
    Interrupted,
    Redirects,
    Other,
}

impl RequestFailure {
    fn of(e: &reqwest::Error) -> Self {
        if e.is_timeout() {
            Self::Timeout
        } else if e.is_dns() {
            Self::Dns
        } else if e.is_connect() {
            Self::Connect
        } else if let Some(status) = e.status() {
            Self::Status(status.as_u16())
        } else if e.is_body() || e.is_decode() {
            Self::Interrupted
        } else if e.is_redirect() {
            Self::Redirects
        } else {
            Self::Other
        }
    }

    fn text(self) -> String {
        match self {
            Self::Timeout => tr!("updater.timeout"),
            Self::Dns => tr!("updater.dnsFailed"),
            Self::Connect => tr!("updater.connectFailed"),
            Self::Status(code) => tr!("updater.httpStatus", code = code),
            Self::Interrupted => tr!("updater.interrupted"),
            Self::Redirects => tr!("updater.redirects"),
            Self::Other => tr!("updater.requestFailed"),
        }
    }
}

/// What the log records about an updater error: fixed English words, never
/// the interface text from `describe` (in Chinese it classifies as nothing
/// but "operation failed").
fn cause(e: &Error) -> Cow<'static, str> {
    match e {
        Error::ChecksumMismatch | Error::MissingChecksum => "SHA-256 checksum mismatch".into(),
        Error::ReleaseNotFound => "not found".into(),
        Error::Prerelease => "a prerelease for the stable channel".into(),
        Error::Reqwest(e) => format!(
            "http_status={:?}; timeout={}; connect={}; body={}; causes={}",
            e.status().map(|s| s.as_u16()),
            e.is_timeout(),
            e.is_connect(),
            e.is_body(),
            revo_core::diagnostics::error_chain(e)
        )
        .into(),
        other => revo_core::diagnostics::failure(&other.to_string()),
    }
}

/// A source that failed: what the dialog says and what the log records.
struct Failed {
    shown: String,
    logged: Cow<'static, str>,
}

impl Failed {
    fn of(e: &Error) -> Self {
        Self {
            shown: describe(e),
            logged: cause(e),
        }
    }

    /// A source address that does not parse (a proxy written into the settings
    /// by hand), or a download address the source does not fetch.
    fn address(shown: String) -> Self {
        Self {
            shown,
            logged: "invalid update address".into(),
        }
    }
}

/// The failures of several sources as one message.
fn join(failures: &[String]) -> String {
    failures
        .iter()
        .cloned()
        .reduce(|first, second| tr!("app.join", first = first, second = second))
        .unwrap_or_default()
}

fn integrity_error(e: &Error) -> bool {
    matches!(e, Error::ChecksumMismatch | Error::MissingChecksum)
}

/// The signed release notes a manifest carries, if any. A post-quantum
/// signature that is not text counts as none, as an installer's does
/// (`PlatformEntry::read`): the keys decide whether the notes may show
/// without one.
pub(crate) fn signed_notes(raw: &serde_json::Value) -> Option<SignedNotes> {
    signed_notes_in(raw.get("revo")?.clone())
}

/// Signed notes as a manifest's `revo` or a language's file holds them.
pub(crate) fn signed_notes_in(mut notes: serde_json::Value) -> Option<SignedNotes> {
    if let Some(fields) = notes.as_object_mut()
        && let Some(kind) = fields.get("pqSignature").and_then(not_text)
    {
        fields.remove("pqSignature");
        // Each check of the same manifest finds it again.
        revo_core::diagnostics::warn(
            "update release notes",
            format_args!("pqSignature is {kind}; taken as none"),
        );
    }
    serde_json::from_value(notes).ok()
}

/// What a JSON value that should be text is instead, for the log; `None`
/// for text and null.
fn not_text(value: &serde_json::Value) -> Option<&'static str> {
    use serde_json::Value;
    match value {
        Value::Bool(_) => Some("a boolean"),
        Value::Number(_) => Some("a number"),
        Value::Array(_) => Some("an array"),
        Value::Object(_) => Some("an object"),
        Value::String(_) | Value::Null => None,
    }
}

/// The changelog entries in signed notes, once they pass the signatures. A
/// language's file must hold that `locale`: the notes a manifest carries hold
/// none, so they cannot stand in for one. The error is for the log only.
pub(crate) fn open_notes(
    notes: &SignedNotes,
    keys: &TrustedKeys,
    version: &str,
    locale: Option<&str>,
) -> Result<Vec<ReleaseEntry>, &'static str> {
    if notes.release_notes.len() > MAX_NOTES_BYTES {
        return Err(SIGNATURE);
    }
    let signatures = Signatures {
        minisign: &notes.signature,
        pq: notes.pq_signature.as_deref(),
    };
    verify_update(
        notes.release_notes.as_bytes(),
        signatures,
        keys,
        Artifact::ReleaseNotes,
        version,
    )?;
    let payload: NotesPayload =
        serde_json::from_str(&notes.release_notes).map_err(|_| "invalid or unsupported data")?;
    if payload.version != version {
        return Err(SIGNATURE);
    }
    if locale.is_some_and(|locale| payload.locale.as_deref() != Some(locale)) {
        return Err("notes in another language");
    }
    let mut releases = payload.releases;
    releases.truncate(MAX_RELEASES);
    Ok(releases)
}

/// What the dialog may show about `version`: the signed entries, once they
/// pass the signature.
fn notes_for(
    signed: Option<&SignedNotes>,
    keys: &TrustedKeys,
    version: &str,
) -> Option<Vec<ReleaseEntry>> {
    let signed = signed?;
    match open_notes(signed, keys, version, None) {
        Ok(releases) => Some(releases),
        Err(e) => {
            log::warn!("release notes rejected: {e}");
            None
        }
    }
}

/// The language whose notes to download, of those a manifest lists
/// (`notes`): the interface's, or the one the dialog falls back to
/// (`notes_in` in frontend/welcome.rs).
#[cfg(test)]
fn notes_locale(raw: &serde_json::Value, interface: &str) -> Option<String> {
    pick_locale(&listed_locales(raw)?, interface)
}

/// The languages a manifest lists notes files for (`notes`).
fn listed_locales(raw: &serde_json::Value) -> Option<Vec<String>> {
    Some(
        raw.get("notes")?
            .as_array()?
            .iter()
            .filter_map(|locale| locale.as_str())
            .filter(|locale| revo_update_signature::is_locale(locale))
            .map(str::to_owned)
            .collect(),
    )
}

/// Of the languages `listed`, the one to show in the `interface` language.
fn pick_locale(listed: &[String], interface: &str) -> Option<String> {
    let fallback = if interface.starts_with("zh-") {
        ["zh-CN", "en-US"]
    } else {
        ["en-US", "zh-CN"]
    };
    std::iter::once(interface)
        .chain(fallback)
        .chain(listed.first().map(String::as_str))
        .find(|locale| listed.iter().any(|l| l == locale))
        .map(str::to_owned)
}

/// The language a language's file says it is in.
fn notes_language(signed: &SignedNotes) -> Option<String> {
    serde_json::from_str::<NotesPayload>(&signed.release_notes)
        .ok()?
        .locale
}

/// The notes of release `version` in this interface's language, when its
/// manifest lists them by language (`raw["notes"]`), from the file of that
/// language, asked of `sources` in turn. Notes found for the same version
/// and language before are taken again without a download. A file that
/// fails its signatures fails from every source; the update goes on
/// without notes either way.
async fn split_notes(
    raw: &serde_json::Value,
    version: &str,
    sources: &[ReleaseSource],
) -> Option<(SignedNotes, Vec<ReleaseEntry>)> {
    let (signed, releases, _) = split_notes_in(listed_locales(raw)?, version, sources).await?;
    Some((signed, releases))
}

/// `split_notes` for the languages `listed`; also says which one it took.
async fn split_notes_in(
    listed: Vec<String>,
    version: &str,
    sources: &[ReleaseSource],
) -> Option<(SignedNotes, Vec<ReleaseEntry>, String)> {
    let locale = pick_locale(&listed, revo_core::i18n::locale().tag())?;
    if let Some(kept) = SPLIT_NOTES.lock().unwrap().as_ref()
        && kept.version == version
        && kept.locale == locale
    {
        return Some((kept.signed.clone(), kept.releases.clone(), locale));
    }
    let keys = TrustedKeys::embedded();
    let name = format!("release-notes.{locale}.json");
    let mut causes = Vec::new();
    for source in sources {
        let Ok(url) = source.release_file(version, &name) else {
            continue;
        };
        let bytes =
            match crate::update_transport::fetch(url, NOTES_TIMEOUT, MAX_NOTES_FILE_BYTES).await {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(e) => {
                    causes.push(cause(&e));
                    continue;
                }
            };
        let opened = serde_json::from_slice(&bytes)
            .ok()
            .and_then(signed_notes_in)
            .ok_or("invalid or unsupported data")
            .and_then(|signed| {
                open_notes(&signed, &keys, version, Some(&locale)).map(|r| (signed, r))
            });
        return match opened {
            Ok((signed, releases)) => {
                *SPLIT_NOTES.lock().unwrap() = Some(SplitNotes {
                    version: version.to_owned(),
                    locale: locale.clone(),
                    listed,
                    signed: signed.clone(),
                    releases: releases.clone(),
                });
                Some((signed, releases, locale))
            }
            Err(e) => {
                log::warn!("release notes rejected: {e}");
                None
            }
        };
    }
    log::warn!("release notes download failed: {}", causes.join("; "));
    None
}

/// The release whose notes to download again after the interface language
/// changed: the offered release's notes came from a language's file, and
/// another of its files is now the one to show.
fn notes_to_relocalize(
    kept: Option<&SplitNotes>,
    offered: Option<&str>,
    interface: &str,
) -> Option<(String, Vec<String>)> {
    let kept = kept.filter(|k| offered == Some(k.version.as_str()))?;
    let wanted = pick_locale(&kept.listed, interface)?;
    (wanted != kept.locale).then(|| (kept.version.clone(), kept.listed.clone()))
}

/// Downloads the offered release's notes again in the new interface language
/// (`crate::catalog::set_locale`). The dialog keeps the notes it has until
/// those pass, and keeps them when they do not.
pub fn language_changed(app: &Host) {
    let offered = status(app).version;
    let interface = revo_core::i18n::locale().tag();
    let wanted = notes_to_relocalize(
        SPLIT_NOTES.lock().unwrap().as_ref(),
        offered.as_deref(),
        interface,
    );
    let Some((version, listed)) = wanted else {
        return;
    };
    let handle = app.clone();
    crate::async_runtime::spawn(async move { relocalize(&handle, version, listed).await });
}

async fn relocalize(app: &Host, version: String, listed: Vec<String>) {
    let settings = app.settings().get();
    let order = sources(settings.update_route, &settings.update_proxy);
    let Some((signed, releases, locale)) = split_notes_in(listed.clone(), &version, &order).await
    else {
        return;
    };
    // Switched again meanwhile: that switch asks for its own language.
    if pick_locale(&listed, revo_core::i18n::locale().tag()).as_deref() != Some(&locale) {
        return;
    }
    let mut kept = false;
    update_status(app, |inner| {
        if inner.status.version.as_deref() != Some(version.as_str()) {
            return;
        }
        inner.status.releases = Some(releases);
        kept = inner.ready.as_ref().is_some_and(|r| r.version == version);
    });
    if kept {
        renote(app, &version, signed);
    }
}

/// Puts `signed` in place of the notes kept with the downloaded installer of
/// `version`, so that the next start shows them too.
fn renote(app: &Host, version: &str, signed: SignedNotes) {
    let Some(dir) = updates_dir(app) else { return };
    let record = dir.join(PENDING);
    let Some(mut pending) = fs::read_to_string(&record)
        .ok()
        .and_then(|text| serde_json::from_str::<Pending>(&text).ok())
        .filter(|p| p.version == version && p.notes_locales.is_some())
    else {
        return;
    };
    pending.signed_notes = Some(signed);
    if let Ok(bytes) = serde_json::to_vec(&pending) {
        let _ = write_new(&record, &bytes);
    }
}

/// The release `source` offers in `channel`: from the manifest that lists
/// the notes by language, or, where the source has none (a release before
/// 0.9.0, a mirror not yet updated), from the one that carries them. A
/// prerelease the stable channel's manifest names fails the source
/// (`Error::Prerelease`): the next one is asked, and an installer kept
/// meanwhile stays.
async fn find(channel: UpdateChannel, source: &ReleaseSource) -> Result<Option<Update>, Failed> {
    let ask = |split: bool| -> Result<_, Failed> {
        Ok(crate::update_transport::check(
            source.manifest(channel, split).map_err(Failed::address)?,
            MANIFEST_TIMEOUT,
            channel == UpdateChannel::Beta,
        ))
    };
    match ask(true)?.await {
        Err(e) if crate::update_transport::not_found(&e) => ask(false)?.await,
        found => found,
    }
    .map_err(|e| Failed::of(&e))
}

/// Whether `channel` offers `version`: the stable channel releases alone,
/// the beta channel prereleases as well.
fn offers(channel: UpdateChannel, version: &str) -> bool {
    channel == UpdateChannel::Beta
        || semver::Version::parse(version).is_ok_and(|version| version.pre.is_empty())
}

/// Checks the chosen channel and offers a newer release without downloading it. Does nothing while
/// another check, download or install is under way. With an update already
/// downloaded the check runs quietly: that update stays offered unless a
/// newer one replaces it. What it finds after a reset (another channel) is
/// dropped; it looks again only if a check was asked for since
/// (`Inner::begin_check`). Nothing it finds changes a starting install.
pub async fn check(app: &Host) {
    check_with_download(app, false).await;
}

/// Rechecks GitHub Releases and downloads the offered installer only when
/// the user explicitly asks. Installation remains a separate action.
pub async fn download(app: &Host) {
    check_with_download(app, true).await;
}

async fn check_with_download(app: &Host, requested_download: bool) {
    restored(app.updates()).await;
    // A quiet check leaves the state as it is, so the state alone cannot keep
    // two checks from running at once. Release builds abort on a panic, so
    // `checking` needs no guard against unwinding.
    let (begun, queued) = {
        let mut inner = app.updates().0.lock().unwrap();
        let before = inner.status.state;
        let begun = inner.begin_check();
        if requested_download && begun.is_none() {
            inner.request_download();
        }
        // Behind a check of the channel before, which looks again once it
        // ends: the state says checking.
        let queued = (inner.status.state != before).then(|| inner.told());
        (begun, queued)
    };
    if let Some(status) = queued {
        publish(app, &status);
    }
    let Some(mut generation) = begun else {
        return;
    };
    let mut download = requested_download;
    loop {
        check_once(app, generation, download).await;
        // Told even when nothing else changed: a check asked for has ended
        // once this passes the count that is told in the status. A download
        // request made during a check is handled by a second pass.
        let mut again = None;
        update_status(app, |inner| again = inner.end_check(generation));
        match again {
            Some((next, download_next)) => {
                generation = next;
                download = download_next;
            }
            None => break,
        }
    }
}

/// Waits until the installer kept from the last run has been read back
/// (`start`). What a check finds decides about that installer: a check
/// before it would not see it, so could not withdraw it, and `restore`,
/// finding that check under way, would leave it on disk to be offered at
/// the next start.
async fn restored(updates: &Updates) {
    // The sender lives as long as `updates`.
    let _ = updates.1.subscribe().wait_for(|done| *done).await;
}

async fn check_once(app: &Host, generation: u64, download_requested: bool) {
    let mut busy = false;
    let mut quiet = false;
    update_status(app, |inner| {
        // `checking` (asked for during the last pass) and `downloading` are
        // this check's own: `begin_check` lets only one run. After a reset
        // since this pass began (another channel) there is nothing to look
        // for, nor may the state say checking: nothing would end that.
        busy = inner.status.state == UpdatePhase::Disabled || !inner.current(generation);
        quiet = inner.ready.is_some();
        if !busy && !quiet {
            inner.status = UpdateStatus {
                state: UpdatePhase::Checking,
                portable: inner.status.portable,
                checked_at: inner.status.checked_at,
                ..Default::default()
            };
        } else if !busy && download_requested {
            // A newer release may be offered while an older verified
            // installer is kept. Show that the explicit recheck is running.
            inner.status.state = UpdatePhase::Checking;
            inner.status.error = None;
            inner.status.received = 0;
            inner.status.total = None;
        }
    });
    if busy {
        return;
    }

    let settings = app.settings().get();
    let sources = sources(settings.update_route, &settings.update_proxy);
    // What each source said: for the dialog, and (`causes`) for the log.
    let mut failures = Vec::new();
    let mut causes = Vec::new();
    let mut found = None;
    for (index, source) in sources.iter().enumerate() {
        match find(settings.update_channel, source).await {
            Ok(update) => {
                found = Some((index, update));
                break;
            }
            Err(e) => {
                failures.push(tr!(
                    "updater.sourceFailed",
                    source = source.label(),
                    error = e.shown
                ));
                causes.push(e.logged);
            }
        }
    }

    let now = now_ms();
    let Some((index, update)) = found else {
        log::warn!("update check failed: {}", causes.join("; "));
        update_found(app, generation, |inner| {
            inner.next_check = now + RETRY_AFTER_MS;
            // A downloaded update can still be installed.
            if inner.ready.is_none() {
                inner.status.state = UpdatePhase::Error;
                inner.status.error = Some(join(&failures));
                inner.status.checked_at = Some(now);
            }
        });
        return;
    };
    let source = sources[index].label();
    let Some(update) = update else {
        // Nothing newer than this version: a kept installer is no longer
        // offered (a withdrawn release).
        let mut had = false;
        update_found(app, generation, |inner| {
            had = inner.ready.take().is_some();
            inner.next_check = now + CHECK_EVERY_MS;
            inner.status = UpdateStatus {
                state: UpdatePhase::UpToDate,
                checked_at: Some(now),
                source: Some(source),
                portable: inner.status.portable,
                ..Default::default()
            };
        });
        if had {
            discard(app);
        }
        return;
    };

    log::info!("update available");
    // Start with the source that answered, then try the others.
    let mut order: Vec<_> = sources[index..]
        .iter()
        .chain(&sources[..index])
        .cloned()
        .collect();
    order.dedup();
    let (signed, releases) = match signed_notes(&update.raw_json) {
        Some(signed) => {
            let releases = notes_for(Some(&signed), &TrustedKeys::embedded(), &update.version);
            (Some(signed), releases)
        }
        None => match split_notes(&update.raw_json, &update.version, &order).await {
            Some((signed, releases)) => (Some(signed), Some(releases)),
            None => (None, None),
        },
    };
    let date = update.date.map(|d| d.unix_timestamp() * 1000);
    let found = UpdateStatus {
        version: Some(update.version.clone()),
        releases: releases.clone(),
        date,
        checked_at: Some(now),
        source: Some(source),
        ..Default::default()
    };
    let mut taken = None;
    update_found(app, generation, |inner| {
        inner.next_check = now + CHECK_EVERY_MS;
        taken = Some(take_up(inner, found, &update.sha256, download_requested));
    });
    let Some(TakenUp {
        download,
        previous,
        withdrawn,
    }) = taken
    else {
        return;
    };
    // Gone before the download, so that a restart cannot offer it again.
    if withdrawn {
        discard(app);
    }
    if !download {
        return;
    }
    // Once the user has agreed to download, show progress and prevent
    // duplicate requests. A channel change can still invalidate this pass.
    let started = update_found(app, generation, |inner| {
        inner.status.state = UpdatePhase::Downloading;
        inner.status.received = 0;
        inner.status.total = None;
        inner.status.error = None;
    });
    if !started {
        return;
    }

    let original = &update.download_url;
    failures.clear();
    causes.clear();
    for source in order {
        let mut attempt = update.clone();
        attempt.download_url = match source.artifact(original, &update.version) {
            Ok(url) => url,
            Err(e) => {
                let e = Failed::address(e);
                failures.push(e.shown);
                causes.push(e.logged);
                continue;
            }
        };
        attempt.timeout = Some(DOWNLOAD_TIMEOUT);
        let mut received = 0u64;
        let mut last = Instant::now();
        let result = attempt
            .download(
                |chunk, total| {
                    received += chunk as u64;
                    if last.elapsed() >= PROGRESS_EVERY {
                        last = Instant::now();
                        update_found(app, generation, |inner| {
                            inner.status.received = received;
                            inner.status.total = total;
                        });
                    }
                },
                || {},
            )
            .await;
        match result {
            Ok(bytes) => {
                let host = source.label();
                let pending = Pending {
                    version: update.version.clone(),
                    channel: settings.update_channel,
                    file: String::new(),
                    sha256: update.sha256.clone(),
                    date,
                    signed_notes: signed.clone().filter(|_| releases.is_some()),
                    source: Some(host.clone()),
                    // Notes from a language's file: the manifest carries none.
                    notes_locales: listed_locales(&update.raw_json)
                        .filter(|_| releases.is_some() && update.raw_json.get("revo").is_none()),
                };
                match keep(app, pending, &bytes) {
                    Ok(ready) => {
                        let kept = update_found(app, generation, |inner| {
                            inner.ready = Some(ready);
                            inner.status.state = UpdatePhase::Ready;
                            inner.status.received = bytes.len() as u64;
                            inner.status.total = Some(bytes.len() as u64);
                            inner.status.source = Some(host);
                        });
                        if kept {
                            log::info!("update downloaded");
                        } else if app.updates().0.lock().unwrap().generation != generation {
                            // Of the channel before a reset, which removed
                            // the folder already; only this check wrote it
                            // since, and a pass for the new channel, if
                            // any, starts only after this one (`check`).
                            discard(app);
                        }
                        return;
                    }
                    Err(e) => {
                        // An io error keeps its code in any language.
                        causes.push(
                            format!("not kept: {}", revo_core::diagnostics::failure(&e)).into(),
                        );
                        failures.push(tr!("updater.saveFailed", error = e));
                        break;
                    }
                }
            }
            Err(e) => {
                let failed = Failed::of(&e);
                failures.push(tr!(
                    "updater.sourceFailed",
                    source = source.label(),
                    error = failed.shown
                ));
                causes.push(failed.logged);
                // A bad artifact is bad from every source.
                if integrity_error(&e) {
                    break;
                }
            }
        }
    }
    log::warn!("update download failed: {}", causes.join("; "));
    let error = tr!("updater.downloadFailed", error = join(&failures));
    update_found(app, generation, |inner| {
        inner.next_check = now + RETRY_AFTER_MS;
        download_failed(inner, previous, error);
    });
}

/// What offering a release a check found leaves to do.
struct TakenUp {
    /// Download its installer: not the one kept already, and this is an
    /// installation.
    download: bool,
    /// The offer a failed download falls back to: the installer kept for an
    /// older release.
    previous: Option<UpdateStatus>,
    /// The installer kept was of a newer release, withdrawn since: it is no
    /// longer offered, and its files go.
    withdrawn: bool,
}

/// Offers the release a check found: `found` has its version, notes and
/// source, `sha256` is its installer's checksum.
fn take_up(
    inner: &mut Inner,
    found: UpdateStatus,
    sha256: &str,
    download_requested: bool,
) -> TakenUp {
    let withdrawn = inner.ready.as_ref().is_some_and(|r| {
        found
            .version
            .as_deref()
            .is_some_and(|version| ranks_above(&r.version, version))
    });
    if withdrawn {
        inner.ready = None;
    }
    let kept = inner.ready.as_ref().is_some_and(|r| {
        found.version.as_deref() == Some(r.version.as_str()) && r.sha256 == sha256
    });
    let previous = (inner.ready.is_some() && !kept && inner.status.state == UpdatePhase::Ready)
        .then(|| inner.status.clone());
    let size = if kept { inner.status.total } else { None };
    let portable = inner.status.portable;
    inner.status = UpdateStatus {
        state: if kept {
            UpdatePhase::Ready
        } else {
            UpdatePhase::Available
        },
        received: size.unwrap_or_default(),
        total: size,
        portable,
        ..found
    };
    TakenUp {
        download: download_requested && !portable && !kept,
        previous,
        withdrawn,
    }
}

/// The found release's installer did not download: the installer kept for an
/// older release stays offered, or the check failed with `error`.
fn download_failed(inner: &mut Inner, previous: Option<UpdateStatus>, error: String) {
    match previous.filter(|_| inner.ready.is_some()) {
        Some(mut offer) => {
            offer.error = Some(error);
            inner.status = offer;
        }
        None => {
            // Keep the release available so a failed download can be retried
            // explicitly without waiting for the next scheduled check.
            inner.status.state = UpdatePhase::Available;
            inner.status.received = 0;
            inner.status.total = None;
            inner.status.error = Some(error);
        }
    }
}

fn updates_dir(app: &Host) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join(UPDATES_DIR))
}

/// A version is only ever part of a file name; anything else stays out.
fn file_name(version: &str) -> Option<String> {
    file_name_for(version, crate::platform::INSTALLER_ARCH)
}

fn file_name_for(version: &str, arch: &str) -> Option<String> {
    (!version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
    .then(|| format!("REVO_{version}_{arch}-setup.exe"))
}

/// Saves a verified installer for later. An older one stays until the new one
/// and its record are written, so a failure leaves the older offer intact.
fn keep(app: &Host, mut pending: Pending, bytes: &[u8]) -> Result<Ready, String> {
    let dir = updates_dir(app).ok_or_else(|| tr!("updater.noDataFolder"))?;
    let name = file_name(&pending.version).ok_or_else(|| tr!("updater.invalidVersion"))?;
    fs::create_dir_all(&dir).map_err(|e| {
        revo_core::diagnostics::file_failure("update cache directory creation", &dir, &e);
        revo_core::os_message::io_error(&e)
    })?;
    let path = dir.join(&name);
    write_new(&path, bytes)?;
    pending.file = name.clone();
    let record = serde_json::to_vec(&pending).map_err(|e| e.to_string())?;
    if let Err(e) = write_new(&dir.join(PENDING), &record) {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let other = entry.file_name();
        if other != name.as_str() && other != PENDING {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(Ready {
        version: pending.version,
        path,
        sha256: pending.sha256,
    })
}

/// Writes through a temporary name, so a crash leaves no half file behind.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let partial = path.with_extension("partial");
    let mut stage = "update cache write temporary file";
    fs::write(&partial, bytes)
        .and_then(|_| {
            stage = "update cache replace file";
            fs::rename(&partial, path)
        })
        .map_err(|e| {
            revo_core::diagnostics::warn(
                stage,
                format!(
                    "{}; temporary_path={}; destination_path={}",
                    revo_core::diagnostics::io(&e),
                    revo_core::diagnostics::path(&partial),
                    revo_core::diagnostics::path(path)
                ),
            );
            let _ = fs::remove_file(&partial);
            revo_core::os_message::io_error(&e)
        })
}

/// Removes the kept installer. Right after an update the old installer may
/// still be running for a moment; the next start tries again.
fn discard(app: &Host) {
    if let Some(dir) = updates_dir(app)
        && let Err(error) = fs::remove_dir_all(&dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        revo_core::diagnostics::file_failure("update cache cleanup", &dir, &error);
    }
}

fn newer(version: &str, than: &str) -> bool {
    match (
        semver::Version::parse(version),
        semver::Version::parse(than),
    ) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

/// Whether release `version` ranks above `than` by SemVer precedence, which
/// leaves build metadata out: of two builds of one release, neither was
/// withdrawn for the other.
fn ranks_above(version: &str, than: &str) -> bool {
    match (
        semver::Version::parse(version),
        semver::Version::parse(than),
    ) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b).is_gt(),
        _ => false,
    }
}

/// Whether an installer kept from an earlier run may still be offered in
/// `channel`, once it passes its signatures again.
fn restorable(pending: &Pending, channel: UpdateChannel) -> bool {
    pending.channel == channel
        && offers(channel, &pending.version)
        && newer(&pending.version, env!("CARGO_PKG_VERSION"))
        && file_name(&pending.version).as_deref() == Some(pending.file.as_str())
}

/// Offers an installer kept from an earlier run after checking it again, or
/// removes it once its version is installed or no longer belongs to the
/// chosen channel.
fn restore(app: &Host) {
    let Some(dir) = updates_dir(app) else { return };
    let generation = app.updates().0.lock().unwrap().generation;
    let Ok(text) = fs::read_to_string(dir.join(PENDING)) else {
        if dir.exists() {
            discard(app);
        }
        return;
    };
    let channel = app.settings().get().update_channel;
    let kept = serde_json::from_str::<Pending>(&text)
        .ok()
        .filter(|p| restorable(p, channel));
    let Some(pending) = kept else {
        discard(app);
        return;
    };
    let path = dir.join(&pending.file);
    let keys = TrustedKeys::embedded();
    let size = match fs::read(&path)
        .map_err(|e| {
            revo_core::diagnostics::file_failure("kept update read", &path, &e);
            Cow::Owned(revo_core::diagnostics::io(&e))
        })
        .and_then(|bytes| {
            if crate::update_transport::verify_sha256(&bytes, &pending.sha256) {
                Ok(bytes.len() as u64)
            } else {
                Err(Cow::Borrowed("SHA-256 checksum mismatch"))
            }
        }) {
        Ok(size) => size,
        Err(e) => {
            log::warn!("kept update dropped: {e}");
            discard(app);
            return;
        }
    };
    let releases = notes_for(pending.signed_notes.as_ref(), &keys, &pending.version);
    // Notes from a language's file: known, so that another language's file is
    // downloaded once the interface language changes.
    if let (Some(listed), Some(signed), Some(releases)) =
        (&pending.notes_locales, &pending.signed_notes, &releases)
        && let Some(locale) = notes_language(signed)
    {
        SPLIT_NOTES
            .lock()
            .unwrap()
            .get_or_insert_with(|| SplitNotes {
                version: pending.version.clone(),
                locale,
                listed: listed.clone(),
                signed: signed.clone(),
                releases: releases.clone(),
            });
    }
    update_status(app, |inner| {
        // No check runs before this (`restored`); a reset (another channel)
        // meanwhile removed the installer.
        if inner.status.state != UpdatePhase::Idle || inner.generation != generation {
            return;
        }
        inner.ready = Some(Ready {
            version: pending.version.clone(),
            path,
            sha256: pending.sha256.clone(),
        });
        inner.status = UpdateStatus {
            state: UpdatePhase::Ready,
            version: Some(pending.version),
            releases,
            date: pending.date,
            received: size,
            total: Some(size),
            source: pending.source,
            portable: inner.status.portable,
            ..Default::default()
        };
    });
}

/// Starts the downloaded installer, which exits REVO and relaunches it.
/// Returns only when it did not start. Must not run on the main thread.
pub fn install(app: &Host) -> Result<(), InstallError> {
    let updates = app.updates();
    let ready = {
        let mut inner = updates.0.lock().unwrap();
        let ready = inner
            .start_install()
            .ok_or_else(|| InstallError::failed(tr!("updater.nothingReady")))?;
        let status = inner.told();
        drop(inner);
        publish(app, &status);
        ready
    };

    let marker = app
        .path()
        .app_local_data_dir()
        .map(|dir| dir.join(RELAUNCH_HIDDEN));
    let hidden = app
        .get_window("main")
        .is_some_and(|w| !w.is_visible().unwrap_or(true));
    if hidden && let Ok(marker) = &marker {
        if let Some(dir) = marker.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(marker, b"");
    }

    log::info!("installing update");
    let failure = launch(app, &ready);
    if let Ok(marker) = &marker {
        let _ = fs::remove_file(marker);
    }
    let error = match &failure {
        Failure::Cancelled => {
            log::info!("update installation cancelled at the administrator prompt");
            InstallError {
                cancelled: true,
                message: tr!("updater.cancelled"),
            }
        }
        Failure::Changed => {
            log::warn!("kept update changed on disk; downloading it again");
            InstallError::failed(tr!("updater.keptChanged"))
        }
        Failure::Other { shown, logged } => {
            log::error!("could not start the update installer: {logged}");
            InstallError::failed(tr!("updater.installerFailed", error = shown))
        }
    };
    let changed = matches!(failure, Failure::Changed);
    update_status(app, |inner| {
        inner.install_failed(changed, (!error.cancelled).then(|| error.message.clone()))
    });
    if changed {
        discard(app);
        let handle = app.clone();
        crate::async_runtime::spawn(async move { check(&handle).await });
    }
    Err(error)
}

/// Why the installer did not start.
enum Failure {
    /// The administrator prompt was declined.
    Cancelled,
    /// The kept installer no longer passes the signature.
    Changed,
    /// What the dialog says, and what the log records.
    Other {
        shown: String,
        logged: Cow<'static, str>,
    },
}

impl Failure {
    /// Rust's text for an io error carries its code ("(os error 5)") in any
    /// language. What it shows is looked up in the interface language where Windows has
    /// it; what it logs keeps only the code.
    fn io(e: &std::io::Error) -> Self {
        Self::Other {
            logged: revo_core::diagnostics::failure(&e.to_string()),
            shown: revo_core::os_message::io_error(e),
        }
    }

    /// A Windows error's message is in the system's language; its code is not.
    fn system(e: &windows::core::Error) -> Self {
        let code = e.code().0 as u32;
        Self::Other {
            shown: revo_core::os_message::hresult_text(code),
            logged: revo_core::diagnostics::failure(&format!("{:#010x}", e.code().0 as u32)),
        }
    }
}

/// Checks the kept installer once more and runs it as earlier releases did:
/// passive, in update mode, relaunching REVO as the user with our own
/// arguments (the current ones may carry a one-time task manager handshake).
/// Exits the process when the installer started.
fn launch(app: &Host, ready: &Ready) -> Failure {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
    use windows::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    // The folder belongs to the user: hold the file against changes from the
    // check until the installer has started.
    let mut file = match fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&ready.path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Failure::Changed,
        Err(e) => {
            revo_core::diagnostics::file_failure("update installer open", &ready.path, &e);
            return Failure::io(&e);
        }
    };
    let mut bytes = Vec::new();
    if let Err(e) = file.read_to_end(&mut bytes) {
        revo_core::diagnostics::file_failure("update installer read", &ready.path, &e);
        return Failure::io(&e);
    }
    if !crate::update_transport::verify_sha256(&bytes, &ready.sha256) {
        return Failure::Changed;
    }
    drop(bytes);
    let held = match Held::new(file, &ready.path) {
        Ok(held) => held,
        Err(e) => {
            revo_core::diagnostics::file_failure("update installer path", &ready.path, &e);
            return Failure::io(&e);
        }
    };

    let path = HSTRING::from(held.path.as_os_str());
    let parameters = HSTRING::from(format!("/P /UPDATE /R /ARGS {UPDATED_ARG}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(path.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        return if e.code() == ERROR_CANCELLED.to_hresult() {
            Failure::Cancelled
        } else {
            revo_core::diagnostics::warn(
                "update installer ShellExecuteExW",
                format!(
                    "{}; path={}",
                    revo_core::diagnostics::code(e.code().0 as u32),
                    // The cache path, which the filter redacts; the real
                    // one may hold an account name it does not know.
                    revo_core::diagnostics::path(&ready.path)
                ),
            );
            Failure::system(&e)
        };
    }
    drop(held);
    crate::exit_now(app)
}

/// The kept installer, from its signature check until it has started. The
/// file stays open without write or delete sharing: it cannot be written,
/// renamed or replaced meanwhile, and no folder above it can be renamed
/// while it is open; a folder with something in it cannot become a
/// junction either. The installer starts from that real path rather than
/// the one it was opened by, where a link (the junction that moving AppData
/// to another drive leaves, say) can be pointed elsewhere at any time.
///
/// Not covered: after the last look (`Held::new`) and before the shell opens
/// the path, the file itself can still be made a reparse point, through a
/// handle that only writes attributes (share modes do not keep that out).
/// One that sends the open elsewhere, a symbolic link, takes the privilege
/// to create symbolic links or developer mode. Closing that gap would mean
/// starting the installer from a place the user cannot write, which only a
/// privileged helper could provide.
struct Held {
    _file: fs::File,
    /// The real path, in the form the shell is given.
    path: PathBuf,
}

impl Held {
    /// Holds `file`, opened by the path `opened`. Fails with
    /// ERROR_STOPPED_ON_SYMLINK where the real path passes a reparse point
    /// (a link's target can change while the file is open), or the file is
    /// no longer what that path leads to.
    fn new(file: fs::File, opened: &Path) -> std::io::Result<Self> {
        let real = final_path(&file)?;
        no_links_on(&real)?;
        let path = opened
            .file_name()
            .and_then(|name| launch_path(&real, name))
            .ok_or_else(linked)?;
        // Again, right before the installer starts.
        if final_path(&file)? != real || reparse_point(&file)? {
            return Err(linked());
        }
        Ok(Self { _file: file, path })
    }
}

/// Where an open file is, every link on the way resolved: `\\?\C:\…`, or
/// `\\?\UNC\…` on a network share.
fn final_path(file: &fs::File) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFinalPathNameByHandleW,
        VOLUME_NAME_DOS,
    };
    let mut buffer = vec![0u16; 512];
    loop {
        let length = unsafe {
            GetFinalPathNameByHandleW(
                HANDLE(file.as_raw_handle()),
                &mut buffer,
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            )
        } as usize;
        if length == 0 {
            return Err(std::io::Error::last_os_error());
        }
        // A buffer too small gets the length it needs, the null included.
        if length < buffer.len() {
            buffer.truncate(length);
            return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer)));
        }
        buffer.resize(length, 0);
    }
}

/// Fails where a folder on the real path `real` is a reparse point, a link
/// or a volume mounted on a folder say: the open file keeps the folders from
/// being renamed, not a link's target from changing. Only attributes are
/// read, which takes no access a folder could deny and no handle that could
/// get in another program's way.
fn no_links_on(real: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    for folder in real.ancestors().skip(1) {
        let attributes = fs::symlink_metadata(folder)?.file_attributes();
        if attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || attributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0
        {
            return Err(linked());
        }
    }
    Ok(())
}

/// Whether `file` is a reparse point. One set after the file was opened,
/// through a handle that only writes attributes (share modes do not keep
/// that out), can make its path lead elsewhere.
fn reparse_point(file: &fs::File) -> std::io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    Ok(file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0)
}

/// The real path `real` (`\\?\…`) in the usual form the shell is given:
/// only if that form leads to the same place (it drops the trailing dot of
/// a folder's name, for one) and the file is still called `name`, whose
/// type decides what the shell does with it.
fn launch_path(real: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    let mut parts = real.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return None;
    };
    let mut path = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = std::ffi::OsString::from(r"\\");
            unc.push(server);
            unc.push(r"\");
            unc.push(share);
            PathBuf::from(unc)
        }
        _ => return None,
    };
    path.extend(parts);
    let same = std::path::absolute(&path).is_ok_and(|usual| usual == path);
    let named = path
        .file_name()
        .is_some_and(|own| own.eq_ignore_ascii_case(name));
    (same && named).then_some(path)
}

/// Why a checked installer is not started: the way to it passes a link.
fn linked() -> std::io::Error {
    use windows::Win32::Foundation::ERROR_STOPPED_ON_SYMLINK;
    std::io::Error::from_raw_os_error(ERROR_STOPPED_ON_SYMLINK.0 as i32)
}

/// Whether the app was relaunched by an update started from the tray; clears the marker.
pub fn take_relaunch_hidden(app: &Host) -> bool {
    app.path()
        .app_local_data_dir()
        .map(|dir| fs::remove_file(dir.join(RELAUNCH_HIDDEN)).is_ok())
        .unwrap_or(false)
}

/// Opens the release page of `version` (the standalone exe updates by hand).
pub fn open_release_page(version: &str) -> Result<(), String> {
    if !version
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return Err(tr!("updater.invalidVersion"));
    }
    crate::shell::open_url(&format!("{REPO}/releases/tag/v{version}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first automatic check waits until onboarding is finished, and a
    /// user who turned checks off never gets one. A manual check does not
    /// use this.
    #[test]
    fn automatic_checks_wait_for_onboarding_and_the_users_answer() {
        assert!(!background_check_due(true, 0, 1_000, 0));
        assert!(background_check_due(true, 1, 1_000, 0));
        assert!(!background_check_due(false, 1, 1_000, 0));
        assert!(!background_check_due(true, 1, 1_000, 2_000));
    }

    /// A newer onboarding version does not hold back the checks of someone
    /// who already went through an earlier one.
    #[test]
    fn an_earlier_onboarding_still_allows_automatic_checks() {
        assert!(background_check_due(true, 1, 1_000, 0));
        assert!(background_check_due(true, 3, 1_000, 0));
    }

    /// Changing the channel looks now only where the daily check would run:
    /// automatic checks on, and onboarding finished or skipped. Not while
    /// onboarding first shows, though checks are on by default there.
    #[test]
    fn a_channel_change_looks_only_where_automatic_checks_may_run() {
        assert!(!unasked_checks_allowed(true, 0), "during first onboarding");
        assert!(!unasked_checks_allowed(false, 1), "automatic checks off");
        assert!(!unasked_checks_allowed(false, 0));
        assert!(unasked_checks_allowed(true, 1));
        assert!(unasked_checks_allowed(true, 3));
    }

    #[test]
    fn copies_of_the_installation_update_through_the_installer() {
        let installed = Path::new(r"C:Program FilesREVOrevo.exe");
        let portable = Path::new(r"C:Downloadsrevo.exe");
        let copy = Path::new(r"C:UsersaAppDataLocaladminrevo-admin-1.exe");
        assert!(installed_image(installed, Some(installed), None, false));
        assert!(installed_image(
            Path::new(r"c:program filesrevoREVO.EXE"),
            Some(installed),
            None,
            false
        ));
        assert!(!installed_image(portable, Some(installed), None, false));
        assert!(!installed_image(portable, None, None, false));
        assert!(installed_image(
            copy,
            Some(installed),
            Some(installed),
            false
        ));
        assert!(!installed_image(
            copy,
            Some(installed),
            Some(portable),
            false
        ));
        let interface = Path::new(r"C:\Program Files\REVO Privileged\revo-taskmgr-ui.exe");
        assert!(installed_image(interface, Some(installed), None, true));
    }

    /// A portable download sets the Task Manager replacement up as well. With
    /// no installation, its copy is told to download the new version rather
    /// than run an installer that would put another REVO in Program Files.
    #[test]
    fn the_task_manager_copy_of_a_portable_download_stays_portable() {
        let interface = Path::new(r"C:\Program Files\REVO Privileged\revo-taskmgr-ui.exe");
        assert!(!installed_image(interface, None, None, true));
    }

    /// Settings that could not be read at start keep a release build from
    /// looking for updates this run, and say so before any other reason.
    #[test]
    fn settings_unread_hold_back_the_update_checks() {
        assert!(disabled_reason(false, false).is_none());
        assert!(disabled_reason(false, true).is_some());
        assert_eq!(disabled_reason(true, true), disabled_reason(false, true));
        assert_ne!(disabled_reason(true, false), disabled_reason(false, true));
    }

    #[test]
    fn sources_are_github_only() {
        let proxy = "https://example.org/";
        assert_eq!(
            sources(UpdateRoute::Direct, proxy),
            vec![ReleaseSource::GitHub]
        );
        assert_eq!(
            sources(UpdateRoute::Proxy, proxy),
            vec![ReleaseSource::GitHub]
        );
        assert_eq!(
            sources(UpdateRoute::Auto, proxy),
            vec![ReleaseSource::GitHub]
        );
    }

    #[test]
    fn proxies_prefix_the_github_url() {
        let url = via(
            "https://github.com/a/b/x.json",
            Some("https://gh-proxy.com/"),
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "https://gh-proxy.com/https://github.com/a/b/x.json"
        );
        assert_eq!(
            ReleaseSource::Proxy("https://gh-proxy.com/".into()).label(),
            "gh-proxy.com"
        );
        assert_eq!(ReleaseSource::GitHub.label(), "GitHub");
    }

    /// A proxy written into the settings by hand that makes no address is
    /// told in the interface's words, not the URL parser's.
    #[test]
    fn a_proxy_that_makes_no_address_is_told_as_such() {
        crate::catalog::register();
        let source = ReleaseSource::Proxy("contoso proxy/".into());
        let error = source.manifest(UpdateChannel::Stable, true).unwrap_err();
        assert_eq!(error, tr!("updater.proxyInvalid"));
        assert_ne!(error, "updater.proxyInvalid");
        assert_eq!(source.label(), "proxy");
    }

    /// Every kind of failed request has a text of its own in the interface's
    /// words, an error status with its code, never reqwest's English.
    #[test]
    fn a_failed_request_is_told_in_the_interfaces_words() {
        crate::catalog::register();
        let kinds = [
            RequestFailure::Timeout,
            RequestFailure::Dns,
            RequestFailure::Connect,
            RequestFailure::Status(404),
            RequestFailure::Interrupted,
            RequestFailure::Redirects,
            RequestFailure::Other,
        ];
        let texts = kinds.map(RequestFailure::text);
        for (i, (kind, text)) in kinds.iter().zip(&texts).enumerate() {
            assert!(!text.starts_with("updater."), "{kind:?} has no text");
            assert!(!texts[..i].contains(text), "{kind:?} is told like another");
        }
        assert!(RequestFailure::Status(503).text().contains("503"));
        // A request that cannot be built fails at once, offline.
        let error = reqwest::Client::new()
            .get("not an address")
            .build()
            .unwrap_err();
        assert_eq!(RequestFailure::of(&error), RequestFailure::Other);
        let error = Error::Reqwest(error);
        assert_ne!(describe(&error), error.to_string());
    }

    /// An error status from the server, as a proxy that lacks a file
    /// answers, is told by its code.
    #[test]
    fn an_error_status_is_told_by_its_code() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime.block_on(async {
            reqwest::Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(format!("http://{address}/"))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap_err()
        });
        server.join().unwrap();
        assert_eq!(RequestFailure::of(&error), RequestFailure::Status(404));
    }

    #[test]
    fn github_manifests_and_assets_are_pinned_to_this_repository() {
        let source = ReleaseSource::GitHub;
        let version = "1.2.3-beta.1";
        for arch in ["x64", "arm64"] {
            let upstream = Url::parse(&format!(
                "{REPO}/releases/download/v{version}/REVO_{version}_{arch}-setup.exe"
            ))
            .unwrap();
            assert_eq!(
                source.artifact_for(&upstream, version, arch).unwrap(),
                upstream
            );
            for foreign in [
                format!(
                    "https://github.com/other/project/releases/download/v{version}/REVO_{version}_{arch}-setup.exe"
                ),
                format!(
                    "https://github.com/rafathamed/REVO-TASK-MANAGER/releases/download/v1.2.2/REVO_{version}_{arch}-setup.exe"
                ),
                format!("https://downloads.example.net/v{version}/REVO_{version}_{arch}-setup.exe"),
            ] {
                assert!(
                    source
                        .artifact_for(&Url::parse(&foreign).unwrap(), version, arch)
                        .is_err(),
                    "{foreign}"
                );
            }
        }
        for (channel, split, file) in [
            (UpdateChannel::Stable, false, "latest.json"),
            (UpdateChannel::Beta, false, "beta.json"),
            (UpdateChannel::Stable, true, "latest-v2.json"),
            (UpdateChannel::Beta, true, "beta-v2.json"),
        ] {
            assert_eq!(
                source.manifest(channel, split).unwrap().as_str(),
                format!("{REPO}/releases/latest/download/{file}")
            );
        }
    }

    /// A language's notes come from the release of their version, wherever
    /// its installer would; a name or version that is not plain makes no
    /// address.
    #[test]
    fn notes_files_are_asked_where_the_release_is() {
        let (version, name) = ("1.2.3-beta.1", "release-notes.de-DE.json");
        let upstream = format!("{REPO}/releases/download/v{version}/{name}");
        assert_eq!(
            ReleaseSource::GitHub
                .release_file(version, name)
                .unwrap()
                .as_str(),
            upstream
        );
        assert_eq!(
            ReleaseSource::Official
                .release_file(version, name)
                .unwrap()
                .as_str(),
            format!("{OFFICIAL_DOWNLOADS}/v{version}/{name}")
        );
        assert_eq!(
            ReleaseSource::Proxy("https://example.org/".into())
                .release_file(version, name)
                .unwrap()
                .as_str(),
            format!("https://example.org/{upstream}")
        );
        crate::catalog::register();
        for (version, name) in [("1.2.3/../x", name), (version, "a/b.json"), ("", name)] {
            assert!(
                ReleaseSource::GitHub.release_file(version, name).is_err(),
                "{version} {name}"
            );
        }
    }

    /// After a language switch, the offered release's notes are downloaded
    /// again only when they came from a language's file and another of its
    /// files is now the one to show.
    #[test]
    fn a_language_switch_downloads_the_notes_of_the_new_language() {
        let kept = SplitNotes {
            version: "1.2.3".into(),
            locale: "en-US".into(),
            listed: ["zh-CN", "en-US", "de-DE"].map(String::from).to_vec(),
            signed: notes(NOTES, None),
            releases: Vec::new(),
        };
        let ask = |offered, interface| notes_to_relocalize(Some(&kept), offered, interface);
        assert_eq!(
            ask(Some("1.2.3"), "de-DE"),
            Some(("1.2.3".to_owned(), kept.listed.clone()))
        );
        assert!(ask(Some("1.2.3"), "zh-TW").is_some());
        // Already in that language, or in the one it falls back to.
        assert_eq!(ask(Some("1.2.3"), "en-US"), None);
        assert_eq!(ask(Some("1.2.3"), "fr-FR"), None);
        // Another release offered now, none, or notes not from a file.
        assert_eq!(ask(Some("1.2.4"), "de-DE"), None);
        assert_eq!(ask(None, "de-DE"), None);
        assert_eq!(notes_to_relocalize(None, Some("1.2.3"), "de-DE"), None);
    }

    /// The interface's language when the release has its notes, else the
    /// one the dialog falls back to; a manifest without the list has none.
    #[test]
    fn notes_are_downloaded_in_the_interface_language_or_its_fallback() {
        let raw = serde_json::json!({ "notes": ["zh-CN", "zh-TW", "en-US", "de-DE", "x", 1] });
        let pick = |interface| notes_locale(&raw, interface);
        assert_eq!(pick("de-DE").as_deref(), Some("de-DE"));
        assert_eq!(pick("zh-TW").as_deref(), Some("zh-TW"));
        assert_eq!(pick("fr-FR").as_deref(), Some("en-US"));
        let chinese = serde_json::json!({ "notes": ["zh-CN", "en-US"] });
        assert_eq!(notes_locale(&chinese, "zh-TW").as_deref(), Some("zh-CN"));
        let other = serde_json::json!({ "notes": ["ja-JP"] });
        assert_eq!(notes_locale(&other, "fr-FR").as_deref(), Some("ja-JP"));
        for raw in [
            serde_json::json!({}),
            serde_json::json!({ "notes": [] }),
            serde_json::json!({ "notes": "en-US" }),
        ] {
            assert_eq!(notes_locale(&raw, "en-US"), None, "{raw}");
        }
    }

    /// The direct route accepts only this repository's exact release asset.
    #[test]
    fn a_direct_download_goes_to_github_only() {
        let (version, arch) = ("1.2.3", "x64");
        let file = format!("REVO_{version}_{arch}-setup.exe");
        let upstream = Url::parse(&format!("{REPO}/releases/download/v{version}/{file}")).unwrap();
        assert_eq!(
            ReleaseSource::GitHub
                .artifact_for(&upstream, version, arch)
                .unwrap(),
            upstream
        );
        for foreign in [
            format!("https://downloads.example.net/v{version}/{file}"),
            format!(
                "https://github.com.example.net/rafathamed/REVO-TASK-MANAGER/releases/download/v{version}/{file}"
            ),
            format!("https://github.com/other/project/releases/download/v{version}/{file}"),
            format!("{REPO}/releases/download/v1.2.2/{file}"),
        ] {
            let address = Url::parse(&foreign).unwrap();
            assert!(
                ReleaseSource::GitHub
                    .artifact_for(&address, version, arch)
                    .is_err(),
                "{address}"
            );
            assert!(
                ReleaseSource::Proxy("https://proxy.example/".into())
                    .artifact_for(&address, version, arch)
                    .is_err(),
                "{address}"
            );
        }
    }

    #[test]
    fn proxy_addresses_are_checked() {
        assert_eq!(
            normalize_proxy(" https://p.example ").unwrap(),
            "https://p.example/"
        );
        assert_eq!(
            normalize_proxy("https://p.example/gh/").unwrap(),
            "https://p.example/gh/"
        );
        assert!(normalize_proxy("http://p.example/").is_err());
        assert!(normalize_proxy("https://p.example/?u=").is_err());
        assert!(normalize_proxy("p.example").is_err());
    }

    #[test]
    fn kept_installers_have_plain_names() {
        assert_eq!(
            file_name_for("0.2.0-beta.1", "x64").as_deref(),
            Some("REVO_0.2.0-beta.1_x64-setup.exe")
        );
        assert_eq!(
            file_name_for("0.2.0-beta.1", "arm64").as_deref(),
            Some("REVO_0.2.0-beta.1_arm64-setup.exe")
        );
        assert_eq!(file_name("../x"), None);
        assert_eq!(file_name("1.0\\x"), None);
        assert_eq!(file_name(""), None);
    }

    // Signed with throwaway keys, never a release key.
    use crate::update_signature::tests::{DATA, DATA_SIG, TEST_KEY, keys, pq_key};
    use crate::update_signature::verify_signed;
    /// `DATA`, signed without a version.
    const DATA_SIG_UNVERSIONED: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRUTFnZVdheU5zTEUvbURUZlN0SGlaRGdENVVoNkhHR0N2WDhFeTNQTXc4d2w1YWowTER1QmpvL0pNck51L3YxTmkwOUtid0ZWa0tmL1JxRFA2MlFXR3pBU3IwNGhXUWd3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMTg2NDgwCWZpbGU6ZGF0YS5iaW4KMW56UFRSTUlyNC9wcFI5aS8wd09xcVZPemp5K2c2VFVwU09CMWRpelpEMlFlSG0yc1ZEMnoxanNYcmROUUd4VFhKeTM2YkxhRTRyMjQyOUFuM0lHRGc9PQo=";
    const NOTES: &str = r####"{"version":"1.2.3","releases":[{"version":"1.2.3","date":"2026-10-20","notes":"### Fixes\n\n- A fix"},{"version":"1.2.2","date":"2026-10-01","notes":"- Older"}]}"####;
    /// `NOTES`, signed for version 1.2.3.
    const NOTES_SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRUTFnZVdheU5zTE5IZ3o5cVhFN0RzaEV0U2dYM0ZsMXlQMHZodjhlNThjdG9NT2Fnb1JDSEVROWpTRG9CWWwrY0RZd1hkeWhZOHlYVmJnUklaaFRXZjFJcEt2UHZLbXdVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMTg2NDkxCWZpbGU6bm90ZXMuanNvbgl2ZXJzaW9uOjEuMi4zCjlrWXp3SUNUazB3MGJ2ZmI5L1psVUtKUkhHMjFRQ1Z3SzhJOVlUT05rUWl5Zmg2Z2VHaU52aFE3YXY3RG9TYm5yNEYxWHJiQWhONUxJc21oMWkrSEFnPT0K";

    #[test]
    fn signatures_cover_the_data_and_the_version() {
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.3").is_ok());
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "v1.2.3").is_ok());
        assert!(verify_signed(b"argus signed datA", DATA_SIG, TEST_KEY, "1.2.3").is_err());
        // Another version's signature cannot vouch for this one.
        assert!(verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.4").is_err());
        assert!(verify_signed(DATA, DATA_SIG_UNVERSIONED, TEST_KEY, "1.2.3").is_err());
        assert!(verify_signed(DATA, "not base64", TEST_KEY, "1.2.3").is_err());
    }

    fn notes(text: &str, pq_signature: Option<String>) -> SignedNotes {
        SignedNotes {
            release_notes: text.into(),
            signature: NOTES_SIG.into(),
            pq_signature,
        }
    }

    #[test]
    fn release_notes_show_only_when_signed() {
        let keys = keys(None, false);
        let signed = notes(NOTES, None);
        let releases = open_notes(&signed, &keys, "1.2.3", None).unwrap();
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].version, "1.2.3");
        assert_eq!(releases[1].notes, "- Older");
        assert!(open_notes(&signed, &keys, "1.2.4", None).is_err());

        let altered = notes(&NOTES.replace("A fix", "A fiX"), None);
        assert!(open_notes(&altered, &keys, "1.2.3", None).is_err());
        assert!(notes_for(Some(&signed), &keys, "1.2.3").is_some());
        assert!(notes_for(Some(&altered), &keys, "1.2.3").is_none());
        assert!(notes_for(None, &keys, "1.2.3").is_none());
        // The notes a manifest carries name no language: they cannot pass
        // for a language's file.
        assert!(open_notes(&signed, &keys, "1.2.3", Some("en-US")).is_err());

        let manifest = serde_json::json!({
            "version": "1.2.3",
            "revo": { "releaseNotes": NOTES, "signature": NOTES_SIG },
        });
        let found = signed_notes(&manifest).unwrap();
        assert_eq!(found.release_notes, NOTES);
        assert_eq!(found.pq_signature, None);
        assert!(signed_notes(&serde_json::json!({ "version": "1.2.3" })).is_none());
    }

    #[test]
    fn release_notes_carry_their_post_quantum_signature() {
        let pq = pq_key();
        let required = keys(Some(&pq), true);
        let signature = pq
            .sign(Artifact::ReleaseNotes, "1.2.3", NOTES.as_bytes())
            .unwrap();
        let manifest = serde_json::json!({
            "version": "1.2.3",
            "revo": { "releaseNotes": NOTES, "signature": NOTES_SIG, "pqSignature": signature },
        });
        let found = signed_notes(&manifest).unwrap();
        assert!(open_notes(&found, &required, "1.2.3", None).is_ok());
        // An installer's signature does not vouch for the notes.
        let installer = pq.sign(INSTALLER, "1.2.3", NOTES.as_bytes()).unwrap();
        assert!(open_notes(&notes(NOTES, Some(installer)), &required, "1.2.3", None).is_err());
        assert!(open_notes(&notes(NOTES, None), &required, "1.2.3", None).is_err());
        // Until they are required, notes without one still show.
        assert!(open_notes(&notes(NOTES, None), &keys(Some(&pq), false), "1.2.3", None).is_ok());
    }

    /// A post-quantum signature that is not text counts as none, as an
    /// installer's does: the notes still show while such signatures are
    /// optional, and not once they are required. The notes and their
    /// minisign signature must still be text.
    #[test]
    fn a_malformed_optional_post_quantum_signature_leaves_the_notes() {
        use serde_json::json;
        let pq = pq_key();
        for wrong in [json!(true), json!(1), json!(["x"]), json!({}), json!(null)] {
            let manifest = json!({
                "version": "1.2.3",
                "revo": { "releaseNotes": NOTES, "signature": NOTES_SIG, "pqSignature": wrong },
            });
            let found = signed_notes(&manifest);
            assert!(
                found
                    .as_ref()
                    .is_some_and(|notes| notes.pq_signature.is_none()),
                "{wrong}"
            );
            assert!(notes_for(found.as_ref(), &keys(Some(&pq), false), "1.2.3").is_some());
            assert!(notes_for(found.as_ref(), &keys(Some(&pq), true), "1.2.3").is_none());
        }
        for revo in [
            json!({ "releaseNotes": 1, "signature": NOTES_SIG }),
            json!({ "releaseNotes": NOTES, "signature": true }),
            json!({ "releaseNotes": NOTES }),
            json!("notes"),
        ] {
            let manifest = json!({ "version": "1.2.3", "revo": revo });
            assert!(signed_notes(&manifest).is_none(), "{revo}");
        }
    }

    #[test]
    fn kept_installer_records_keep_the_sha256_checksum() {
        let old: Pending = serde_json::from_str(
            r#"{"version":"1.2.3","channel":"stable","file":"REVO_1.2.3_x64-setup.exe","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","date":null,"signedNotes":null,"source":null}"#,
        ).unwrap();
        assert_eq!(old.sha256, "a".repeat(64));
        let kept = Pending {
            signed_notes: Some(notes(NOTES, Some("notes pq".into()))),
            ..old
        };
        let again: Pending = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(again.sha256, "a".repeat(64));
        assert_eq!(again.notes_locales, None);
        let split = Pending {
            notes_locales: Some(vec!["zh-CN".into(), "de-DE".into()]),
            ..again
        };
        let again: Pending = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
        assert_eq!(
            again.notes_locales.as_deref(),
            Some(&["zh-CN".to_owned(), "de-DE".to_owned()][..])
        );
        assert_eq!(
            again.signed_notes.unwrap().pq_signature.as_deref(),
            Some("notes pq")
        );
    }

    #[test]
    fn release_notes_carry_their_translations() {
        let payload: NotesPayload = serde_json::from_str(
            r#"{"version":"1.2.3","releases":[
                {"version":"1.2.3","date":"2026-10-21","notes":"- 修复","translations":{"en-US":"- A fix"}},
                {"version":"1.2.2","date":"2026-10-12","notes":"- 旧版"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(payload.releases[0].translations["en-US"], "- A fix");
        // Notes signed before translations existed still read.
        assert!(payload.releases[1].translations.is_empty());
        // The interface gets them; an entry without any has no field for them.
        let sent = serde_json::to_value(&payload.releases).unwrap();
        assert_eq!(sent[0]["translations"]["en-US"], "- A fix");
        assert!(sent[1].get("translations").is_none());
    }

    #[test]
    fn the_log_gets_fixed_words_in_any_interface_language() {
        // The dialog's text (`describe`) is in the interface language; the log
        // classifies the error itself.
        for (error, logged) in [
            (Error::MissingChecksum, SIGNATURE),
            (Error::ChecksumMismatch, SIGNATURE),
            (Error::ReleaseNotFound, "not found"),
            (Error::Prerelease, "a prerelease for the stable channel"),
        ] {
            assert_eq!(cause(&error), logged);
        }
        assert_eq!(
            verify_signed(DATA, DATA_SIG, TEST_KEY, "1.2.4"),
            Err(SIGNATURE)
        );
        let altered = notes(&NOTES.replace("A fix", "A fiX"), None);
        assert_eq!(
            open_notes(&altered, &keys(None, false), "1.2.3", None).err(),
            Some(SIGNATURE)
        );

        // An installer that did not start: its error code, never the system's
        // message around it.
        let Failure::Other { logged, .. } = Failure::io(&std::io::Error::from_raw_os_error(5))
        else {
            panic!("an io error is another failure");
        };
        assert_eq!(logged, "access denied (os error 5)");
        let e = windows::core::Error::from_hresult(windows::core::HRESULT(0x8007_0002_u32 as i32));
        let Failure::Other { logged, .. } = Failure::system(&e) else {
            panic!("a Windows error is another failure");
        };
        assert_eq!(logged, "not found (os error 2)");
    }

    fn ready(version: &str) -> Inner {
        let mut inner = Inner::new(UpdateStatus {
            state: UpdatePhase::Ready,
            version: Some(version.into()),
            ..Default::default()
        });
        inner.ready = Some(Ready {
            version: version.into(),
            path: PathBuf::from(version),
            sha256: String::new(),
        });
        inner
    }

    #[test]
    fn an_installer_is_downloaded_only_after_an_explicit_request() {
        let found = |version: &str| UpdateStatus {
            version: Some(version.into()),
            ..Default::default()
        };
        let hash = "a".repeat(64);

        let mut background = Inner::new(UpdateStatus {
            state: UpdatePhase::Checking,
            ..Default::default()
        });
        let background_offer = take_up(&mut background, found("1.0.0"), &hash, false);
        assert!(!background_offer.download);
        assert_eq!(background.status.state, UpdatePhase::Available);

        let mut requested = Inner::new(UpdateStatus {
            state: UpdatePhase::Checking,
            ..Default::default()
        });
        let requested_offer = take_up(&mut requested, found("1.0.0"), &hash, true);
        assert!(requested_offer.download);
        assert_eq!(requested.status.state, UpdatePhase::Available);

        let mut portable = Inner::new(UpdateStatus {
            state: UpdatePhase::Checking,
            portable: true,
            ..Default::default()
        });
        let portable_offer = take_up(&mut portable, found("1.0.0"), &hash, true);
        assert!(!portable_offer.download);
        assert!(portable.status.portable);
    }

    #[test]
    fn a_download_requested_during_a_check_runs_in_a_second_pass() {
        let mut inner = Inner::new(UpdateStatus {
            state: UpdatePhase::Available,
            version: Some("1.0.0".into()),
            ..Default::default()
        });
        let first = inner.begin_check().unwrap();
        inner.request_download();
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert_eq!(inner.end_check(first), Some((first, true)));
        assert_eq!(inner.end_check(first), None);
    }

    #[test]
    fn a_failed_download_leaves_the_release_available_for_retry() {
        let mut inner = Inner::new(UpdateStatus {
            state: UpdatePhase::Downloading,
            version: Some("1.0.0".into()),
            ..Default::default()
        });
        download_failed(&mut inner, None, "network failed".into());
        assert_eq!(inner.status.state, UpdatePhase::Available);
        assert_eq!(inner.status.version.as_deref(), Some("1.0.0"));
        assert_eq!(inner.status.error.as_deref(), Some("network failed"));
    }

    /// Switching channels while a check fetches, with a check of the new
    /// channel asked for (automatic checks on, or "Check now"): the check
    /// drops what it found for the old channel and looks again.
    #[test]
    fn a_check_drops_what_it_finds_after_a_channel_switch_and_looks_again() {
        let mut inner = ready("0.2.0");
        let first = inner.begin_check().unwrap();
        assert_eq!(inner.begin_check(), None, "one check at a time");
        assert_eq!(inner.status.state, UpdatePhase::Ready, "answered by it");
        // The kept update goes, and the check's result for the old channel
        // no longer applies.
        assert!(inner.reset());
        assert!(inner.ready.is_none());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert!(!inner.current(first));
        // The new channel is asked for: it follows the running check.
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert_eq!(inner.begin_check(), None, "asked for once");
        // It runs again for the new channel, then ends.
        let (second, download) = inner.end_check(first).unwrap();
        assert!(!download);
        assert!(inner.current(second));
        assert_eq!(inner.end_check(second), None);
        assert_eq!(inner.begin_check(), Some(second));
        assert_eq!(inner.end_check(second), None);
        // With no check running, a reset just goes idle.
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
    }

    /// Switching channels while a check fetches, with nothing asked for
    /// since (automatic checks off, or onboarding not yet behind): the
    /// check drops what it found for the old channel and ends there, with
    /// no second request.
    #[test]
    fn a_channel_switch_unasked_for_ends_the_check_under_way() {
        let mut inner = Inner::new(UpdateStatus::default());
        let first = inner.begin_check().unwrap();
        inner.status.state = UpdatePhase::Checking;
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert!(!inner.current(first));
        assert_eq!(inner.end_check(first), None, "no check of the new channel");
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        // "Check now" afterwards checks the new channel.
        let second = inner.begin_check().unwrap();
        assert_ne!(second, first);
        assert!(inner.current(second));
        assert_eq!(inner.end_check(second), None);

        // Asked for, then switched again with nothing asked for: the request
        // was for a channel left behind too.
        let third = inner.begin_check().unwrap();
        assert!(inner.reset());
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert!(inner.reset());
        assert_eq!(inner.status.state, UpdatePhase::Idle);
        assert_eq!(inner.end_check(third), None);
        assert!(inner.begin_check().is_some(), "none running");
    }

    /// A check asked for while one of the same channel runs is answered by
    /// that one: it neither says anything new nor runs twice.
    #[test]
    fn a_check_asked_for_during_one_of_its_channel_is_answered_by_it() {
        let mut inner = Inner::new(UpdateStatus::default());
        let first = inner.begin_check().unwrap();
        inner.status.state = UpdatePhase::Checking;
        assert_eq!(inner.begin_check(), None);
        assert_eq!(inner.status.state, UpdatePhase::Checking);
        assert_eq!(inner.end_check(first), None);
    }

    #[test]
    fn checks_and_resets_leave_a_starting_installer_alone() {
        let mut inner = ready("0.2.0");
        let generation = inner.begin_check().unwrap();
        let installing = inner.start_install().unwrap();
        assert_eq!(installing.version, "0.2.0");
        assert_eq!(inner.status.state, UpdatePhase::Installing);
        assert!(inner.start_install().is_none(), "installing already");
        // A newer release found by the quiet check meanwhile is not applied,
        // nor taken as the offer to fall back to.
        assert!(!inner.current(generation));
        assert!(!inner.reset());
        assert_eq!(inner.end_check(generation), None);
        // The administrator prompt declined: the same update offered again.
        inner.install_failed(false, None);
        assert_eq!(inner.status.state, UpdatePhase::Ready);
        assert_eq!(inner.status.version.as_deref(), Some("0.2.0"));
        assert_eq!(inner.ready.as_ref().unwrap().version, "0.2.0");
        // Only an installing state is ended by the install.
        inner.install_failed(true, Some("changed".into()));
        assert_eq!(inner.status.state, UpdatePhase::Ready);
        inner.start_install().unwrap();
        inner.install_failed(true, Some("changed".into()));
        assert_eq!(inner.status.state, UpdatePhase::Error);
        assert!(inner.ready.is_none());
    }

    /// A check that finds an older release than the installer kept, still
    /// newer than this copy (the manifest went back: the kept release was
    /// withdrawn), offers the kept one no more, even when the older release
    /// then fails to download. A newer release's failed download leaves the
    /// kept one offered.
    #[test]
    fn a_withdrawn_release_is_not_offered_again() {
        let found = |version: &str| UpdateStatus {
            version: Some(version.into()),
            ..Default::default()
        };
        let mut inner = ready("0.9.0");
        let taken = take_up(&mut inner, found("0.8.0"), "", false);
        assert!(
            !taken.download,
            "checks never download without user consent"
        );
        assert!(taken.withdrawn, "its files go too");
        assert_eq!(
            (inner.status.state, inner.status.version.as_deref()),
            (UpdatePhase::Available, Some("0.8.0"))
        );
        assert!(inner.ready.is_none());
        assert!(inner.start_install().is_none());

        let mut inner = ready("0.8.0");
        let taken = take_up(&mut inner, found("0.9.0"), "", false);
        assert!(!taken.download);
        assert!(!taken.withdrawn);
        assert_eq!(
            (inner.status.state, inner.status.version.as_deref()),
            (UpdatePhase::Available, Some("0.9.0"))
        );
        // The previous verified installer remains on disk, but the newer
        // release is only offered; it is not silently downloaded or installed.
        assert_eq!(inner.ready.as_ref().unwrap().version, "0.8.0");

        // The kept release found again: nothing to download.
        let mut inner = ready("0.8.0");
        let taken = take_up(&mut inner, found("0.8.0"), "", false);
        assert!(!taken.download && !taken.withdrawn);
        assert_eq!(inner.status.state, UpdatePhase::Ready);

        // Another build of the kept release, which ranks the same, is still
        // offered for a deliberate download from the GitHub release page.
        let mut inner = ready("0.9.0+2");
        let taken = take_up(&mut inner, found("0.9.0+1"), "", false);
        assert!(!taken.download);
        assert!(!taken.withdrawn);
        assert_eq!(inner.status.state, UpdatePhase::Available);
    }

    /// A check waits until the installer kept from the last run is read
    /// back (`start`), so that it can withdraw that installer as well.
    #[test]
    fn checks_wait_for_the_kept_installer() {
        use futures_util::FutureExt;
        let updates = Updates(
            Mutex::new(Inner::new(UpdateStatus::default())),
            tokio::sync::watch::Sender::new(false),
        );
        let mut waiting = Box::pin(restored(&updates));
        assert!(waiting.as_mut().now_or_never().is_none());
        *updates.0.lock().unwrap() = ready("0.9.0");
        updates.1.send_replace(true);
        assert!(waiting.now_or_never().is_some());
        let mut inner = updates.0.lock().unwrap();
        let found = UpdateStatus {
            version: Some("0.8.0".into()),
            ..Default::default()
        };
        assert!(take_up(&mut inner, found, "", false).withdrawn);
        drop(inner);
        // Later checks do not wait.
        assert!(Box::pin(restored(&updates)).now_or_never().is_some());
    }

    /// Without the updater's thread (none could be made), nothing reads the
    /// kept installer back, so checks do not wait for it.
    #[test]
    fn checks_do_not_wait_without_the_updater_thread() {
        use futures_util::FutureExt;
        let updates = Updates(
            Mutex::new(Inner::new(UpdateStatus::default())),
            tokio::sync::watch::Sender::new(false),
        );
        // No thread can reserve a stack this large.
        let builder = std::thread::Builder::new().stack_size(1 << 62);
        spawn_worker(builder, &updates, || {});
        assert!(Box::pin(restored(&updates)).now_or_never().is_some());
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(newer("0.2.0", "0.1.0"));
        assert!(newer("0.2.0", "0.2.0-beta.2"));
        assert!(newer("0.2.0-beta.10", "0.2.0-beta.2"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("x", "0.1.0"));
    }

    /// The stable channel offers releases alone: an installer kept for a
    /// prerelease is not offered there either (a manifest naming one fails
    /// its source, `update_transport`). The beta channel takes both.
    #[test]
    fn the_stable_channel_takes_no_prereleases() {
        let (stable, beta) = (UpdateChannel::Stable, UpdateChannel::Beta);
        assert!(offers(stable, "1.2.3"));
        assert!(offers(stable, "1.2.3+583.g4c638d7"));
        assert!(!offers(stable, "1.2.3-beta.1"));
        assert!(!offers(stable, "1.2.3-583"));
        assert!(offers(beta, "1.2.3-beta.1"));
        assert!(offers(beta, "1.2.3"));

        let kept = |version: &str, channel| Pending {
            version: version.into(),
            channel,
            file: file_name(version).unwrap(),
            sha256: String::new(),
            date: None,
            signed_notes: None,
            source: None,
            notes_locales: None,
        };
        assert!(restorable(&kept("999.0.0", stable), stable));
        assert!(!restorable(&kept("999.0.0-beta.1", stable), stable));
        assert!(restorable(&kept("999.0.0-beta.1", beta), beta));
        assert!(restorable(&kept("999.0.0", beta), beta));
        // Kept in the other channel, or no newer than this copy.
        assert!(!restorable(&kept("999.0.0", beta), stable));
        assert!(!restorable(&kept("0.0.1", stable), stable));
    }

    /// A folder of its own for one test, removed with what is in it.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("revo-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        /// `<folder>\updates\<name>`, written with `content`.
        fn installer(&self, folder: &str, name: &str, content: &[u8]) -> PathBuf {
            let updates = self.0.join(folder).join("updates");
            fs::create_dir_all(&updates).unwrap();
            let path = updates.join(name);
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // Links are removed, never followed.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn set_reparse_point(path: &Path, access: u32, data: &[u8]) {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;
        let handle = fs::OpenOptions::new()
            .access_mode(access)
            // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
            .custom_flags(0x0220_0000)
            .open(path)
            .unwrap();
        let mut returned = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(handle.as_raw_handle()),
                // FSCTL_SET_REPARSE_POINT
                0x0009_00a4,
                Some(data.as_ptr().cast()),
                data.len() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .unwrap();
    }

    /// Makes `link` a directory junction to `target`, or points it there
    /// again: a junction needs no privilege, unlike a symbolic link.
    fn junction(link: &Path, target: &Path) {
        let _ = fs::create_dir(link);
        let substitute: Vec<u16> = format!(r"\??\{}", target.display())
            .encode_utf16()
            .collect();
        let length = (substitute.len() * 2) as u16;
        // IO_REPARSE_TAG_MOUNT_POINT, then the name offsets and lengths.
        let mut data = 0xa000_0003u32.to_le_bytes().to_vec();
        for value in [length + 12, 0, 0, length, length + 2, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in substitute.into_iter().chain([0, 0]) {
            data.extend_from_slice(&value.to_le_bytes());
        }
        // GENERIC_WRITE
        set_reparse_point(link, 0x4000_0000, &data);
    }

    /// Opens the installer as `launch` does.
    fn open_installer(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
            .open(path)
            .unwrap()
    }

    /// The installer starts from where the checked file is: a link on the
    /// way there (the junction that moving AppData leaves, say) can be
    /// pointed elsewhere after the check. The open file keeps itself and
    /// the folders on its real path in place, with no handle on them.
    #[test]
    fn the_installer_that_starts_is_the_one_checked() {
        let scratch = Scratch::new("update-launch");
        let name = "REVO_1.2.3_x64-setup.exe";
        scratch.installer("real", name, b"checked");
        scratch.installer("other", name, b"swapped");
        let link = scratch.0.join("link");
        junction(&link, &scratch.0.join("real"));
        let opened = link.join("updates").join(name);
        let held = Held::new(open_installer(&opened), &opened).unwrap();

        junction(&link, &scratch.0.join("other"));
        assert_eq!(fs::read(&opened).unwrap(), b"swapped");
        assert_eq!(fs::read(&held.path).unwrap(), b"checked");
        assert!(fs::rename(scratch.0.join("real"), scratch.0.join("moved")).is_err());
        let updates = held.path.parent().unwrap();
        assert!(fs::rename(updates, updates.with_file_name("moved")).is_err());
        assert!(
            fs::OpenOptions::new()
                .append(true)
                .open(&held.path)
                .is_err()
        );
    }

    /// A folder on the real path that is a link fails: its target could
    /// change while the file is open.
    #[test]
    fn folders_that_are_links_are_refused() {
        let scratch = Scratch::new("update-folders");
        let name = "REVO_1.2.3_x64-setup.exe";
        let real = fs::canonicalize(scratch.installer("real", name, b"checked")).unwrap();
        no_links_on(&real).unwrap();
        junction(&scratch.0.join("link"), &scratch.0.join("real"));
        let through = fs::canonicalize(&scratch.0)
            .unwrap()
            .join("link")
            .join("updates")
            .join(name);
        assert_eq!(
            no_links_on(&through).unwrap_err().raw_os_error(),
            linked().raw_os_error()
        );
    }

    /// The shell gets the real path in its usual form, as long as that form
    /// leads to the same place and still names the installer.
    #[test]
    fn the_shell_gets_the_real_path_in_its_usual_form() {
        let name = std::ffi::OsStr::new("REVO_1.2.3_x64-setup.exe");
        let usual = |real: &str| launch_path(Path::new(real), name);
        for (real, expected) in [
            (
                r"\\?\C:\Users\a\AppData\Local\com.rafathamed.revo.taskmanager\updates\REVO_1.2.3_x64-setup.exe",
                r"C:\Users\a\AppData\Local\com.rafathamed.revo.taskmanager\updates\REVO_1.2.3_x64-setup.exe",
            ),
            // AppData moved to another drive, or kept on a network share.
            (
                r"\\?\D:\Local\updates\REVO_1.2.3_x64-setup.exe",
                r"D:\Local\updates\REVO_1.2.3_x64-setup.exe",
            ),
            (
                r"\\?\UNC\server\share\Local\updates\REVO_1.2.3_x64-setup.exe",
                r"\\server\share\Local\updates\REVO_1.2.3_x64-setup.exe",
            ),
            (
                r"\\?\C:\updates\revo_1.2.3_X64-SETUP.EXE",
                r"C:\updates\revo_1.2.3_X64-SETUP.EXE",
            ),
        ] {
            assert_eq!(usual(real).as_deref(), Some(Path::new(expected)), "{real}");
        }
        for real in [
            // Another name: the shell would take it for another type of file.
            r"\\?\C:\updates\REVO_1.2.3_x64-setup.scr",
            // In the usual form the folder "a." is "a", another folder.
            r"\\?\C:\a.\updates\REVO_1.2.3_x64-setup.exe",
            // No usual form.
            r"\\?\Volume{6ec3ebe2-0000-0000-0000-100000000000}\updates\REVO_1.2.3_x64-setup.exe",
            r"C:\updates\REVO_1.2.3_x64-setup.exe",
        ] {
            assert_eq!(usual(real), None, "{real}");
        }
    }

    /// A file that became a reparse point after it was opened may lead
    /// elsewhere by its path: it is not started.
    #[test]
    fn an_installer_turned_into_a_link_is_not_started() {
        let scratch = Scratch::new("update-tagged");
        let path = scratch.installer("real", "REVO_1.2.3_x64-setup.exe", b"checked");
        let file = open_installer(&path);
        // A third-party tag no filter handles, set through a handle that
        // only writes attributes: share modes do not keep that out.
        let mut data = 0x0000_1234u32.to_le_bytes().to_vec();
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&[0x41; 16]);
        data.extend_from_slice(b"test");
        // FILE_WRITE_ATTRIBUTES
        set_reparse_point(&path, 0x0100, &data);
        assert!(Held::new(file, &path).is_err());
    }
}
