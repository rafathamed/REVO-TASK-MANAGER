# Updates

This page describes update checks, notifications, GitHub releases, and installer integrity.

## Checking for updates

- **Check for updates automatically** is enabled by default. REVO checks about one minute after startup, then daily; a failed check is retried after about six hours. You can turn automatic checks off in Settings.
- **Manual check** is available in Settings and on the About page.
- **Update channel** defaults to **Stable**. **Beta** also checks pre-releases published on GitHub.
- Development builds skip update checks.

## When an update is available

REVO reads release metadata from the REVO GitHub Releases repository. If a manifest lists translated release notes, it may also fetch the selected language's small JSON notes file to display in the app.

For an installed copy, click **Download** in REVO. The app downloads the installer from GitHub and checks its SHA-256 checksum against the value in the release manifest. Only after the checksum matches does the app offer **Restart and update**. Installing is a separate action and may require administrator permission.

The app does not download installers in the background, install updates automatically, or restart without your action. A portable copy opens the GitHub release page; download the new portable file yourself and replace the old executable.

## Installer integrity

Each release manifest includes a SHA-256 checksum for its installer. REVO computes the checksum of the downloaded bytes and rejects the installer if it does not match the manifest. This detects corruption or a mismatch between the published manifest and installer. Because both the manifest and installer come from the same GitHub repository over HTTPS, SHA-256 is not an independent digital signature; trust in the published checksum depends on the security of the GitHub repository and account.

## Notifications and release notes

When a new version is found, REVO can show a status-bar notice, a bottom-right toast, or a Windows notification. Settings control whether update notifications appear and whether release notes are shown after the app version changes. The system tray also indicates an available update.

Release notes use the current interface language when a translation is available. Choose **View on GitHub** to browse all published versions.

## Network and privacy

Background checks retrieve release metadata and may fetch a language-specific release-notes JSON file when the manifest lists one. Installer binaries are downloaded only after the user clicks **Download**. REVO does not use Cloudflare mirrors, custom proxies, other update servers, or background telemetry. GitHub receives normal request metadata such as public IP, request time, resource URL, and user-agent. REVO does not upload process lists, hardware inventories, settings, history, or diagnostic logs.

See the [network audit](../../../NETWORK_AUDIT.md) for the full scope and validation limitations.
