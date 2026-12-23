# Commits and releases

This page describes REVO TASK MANAGER CI, stable releases, and update signing.

## Continuous integration

[revo-ci.yml](../../.github/workflows/revo-ci.yml) runs on pushes to main and revo-integration, and on pull requests targeting main. It checks Rust formatting, Rust and JavaScript tests, localization and documentation, and builds Windows x64. It also uploads an unsigned test installer as a seven-day GitHub Actions artifact.

## REVO releases

[revo-release.yml](../../.github/workflows/revo-release.yml) is the only publishing workflow. It runs when a stable v* tag points to a commit on main, and verifies that the tag matches the project versions and changelog.

Before the first signed release:
1. Generate a REVO-owned Minisign key pair.
2. Put the public key in resources/app.json.
3. Add REVO_SIGNING_PRIVATE_KEY and REVO_SIGNING_PRIVATE_KEY_PASSWORD to GitHub Actions Secrets.
4. Follow [update signing setup](../../SIGNING_SETUP.md).

The workflow builds a Windows x64 installer, signs the installer and release notes with the REVO key, and publishes them to GitHub Releases. It does not reuse Argus signing keys or the former developer's signing services. Authenticode signing is not currently configured, so Windows SmartScreen may warn when the installer is launched.

## Update behavior

- The app checks automatically after startup and also offers a manual check in Settings.
- The only update source is REVO's GitHub Releases.
- The installed app never downloads or installs an update automatically; it opens the release page so the user can choose to download and install.
- No mirrors, proxies, or external update servers are used.

## Source and license requirements

Preserve AGPL-3.0, original copyright notices, and third-party notices. Do not remove mandatory attribution from this derivative.
