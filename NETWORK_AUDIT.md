# REVO TASK MANAGER — network audit

Audit date: 2026-12-23  
Source baseline: Ray-lea/Argus commit 6fb011937cbc627f8e6f12d5b8fb9d13cc2e3d5d.

## Scope

The original source tree was reviewed for application networking, update routing,
driver downloads, community endpoints, website deployment, telemetry, and
local network monitoring. The upstream website and its deployment surface have
been removed from this desktop-only REVO repository.

## Runtime network controls

- The updater's active source selector returns GitHub Releases only.
- Update requests require HTTPS and a GitHub-controlled host.
- Redirects are restricted to github.com, api.github.com, and
  *.githubusercontent.com.
- The updater bypasses system proxies; mirror and custom proxy routes are not
  exposed in Settings.
- Background update checks retrieve release metadata and may fetch a small,
  language-specific release-notes JSON file when the manifest lists one.
- Installer binaries are downloaded only after the user explicitly clicks
  Download in the app.
- The app verifies the downloaded installer against the SHA-256 checksum in
  the GitHub release manifest before marking it ready. Installation requires
  a separate user action; there is no silent download, automatic install, or
  automatic restart.
- Portable copies open the GitHub release page for manual download and
  replacement; they do not perform an in-app update.
- The privileged service no longer depends on an HTTP client.
- PawnIO package downloads are disabled. Kernel sensor support requires a
  compatible driver installed separately by the user.
- The network monitor uses Windows ETW to inspect local per-process connection
  activity; that monitoring data is not uploaded by REVO.
- No usage telemetry, advertising trackers, analytics beacons, or automatic
  crash-report uploads are included.

## User-initiated network activity

Opening the repository, discussions, or a release page launches the user's
default browser. Update checks, optional release-notes JSON fetches, and
explicit installer downloads contact GitHub directly. GitHub receives normal request metadata, including public IP, request
time, resource URL, and user-agent. REVO does not send process lists, hardware
inventories, settings, history, file paths, or diagnostic logs.

## Build-time network activity

GitHub Actions may contact GitHub, the Node package registry, crates.io, and
SourceForge to obtain build tools such as NSIS. These are build-environment
requests and are not runtime endpoints used by the installed application.

## Validation status and limitation

The code-level policy is covered by updater unit tests and Windows CI build
checks. This audit is a static source review; it is not a packet-capture report.
A final runtime capture with Windows Firewall, Procmon, or an equivalent tool
on a real Windows installation is still required before claiming that every
possible runtime connection has been empirically ruled out.
