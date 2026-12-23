# Updates

This page describes update checks, notifications, GitHub release pages, and signature verification in REVO.

## Checking for updates

- **Check for updates automatically** is enabled by default. REVO checks about one minute after startup, then daily; a failed check is retried after about six hours. You can turn automatic checks off in Settings.
- **Manual check** is available in Settings and on the About page.
- **Update channel** defaults to **Stable**. **Beta** also checks pre-releases published on GitHub.
- Development builds skip update checks.

## When an update is available

REVO reads version information and available signed release notes from REVO GitHub Releases, then displays the version and notes in the app.

Choose **View on GitHub Releases** to open the corresponding REVO release page. The app does not download installers in the background and does not install or restart automatically. Download the Windows installer from GitHub Releases and run it manually. The portable version also requires a manual download and file replacement.

## Signature verification

REVO's release workflow signs installers and release notes with a project-owned Minisign key. Once the REVO public key is configured, the app can verify signed release notes. The installer and its signature file are published together on GitHub Releases. After downloading manually, follow the steps in [update signing](../../development/signing.md) to verify the files.

Before the first release, generate a REVO-owned key and configure the public key and GitHub Actions Secrets as described in [SIGNING_SETUP.md](../../../SIGNING_SETUP.md). Never reuse Argus signing keys.

## Notifications and release notes

When a new version is found, REVO can show a status-bar notice, a bottom-right toast, or a Windows notification. Settings control whether update notifications appear and whether release notes are shown after the app version changes. The system tray also indicates an available update.

Release notes use the current interface language when a translation is available. Choose **View on GitHub Releases** to browse all published versions.

## Network and privacy

Update checks connect only to GitHub over HTTPS. REVO does not use Cloudflare mirrors, proxies, other update servers, or background telemetry. GitHub receives normal request metadata such as public IP, request time, resource URL, and user-agent. REVO does not upload process lists, hardware inventories, settings, history, or diagnostic logs.

See the [network audit](../../../NETWORK_AUDIT.md) for the full scope and validation limitations.
