# REVO TASK MANAGER — contributor rules

## Project identity and legal status

- This repository contains REVO TASK MANAGER, a modified derivative of Argus.
- Preserve AGPL-3.0-or-later, original copyright notices, and all third-party notices.
- Do not imply that RAFAT HAMED authored upstream components. Record REVO changes separately.
- Do not restore Argus branding, the former website, community links, mirrors, or proxy services.

## Network and privacy policy

- Installed application network access is limited to HTTPS requests to this repository's GitHub Releases and GitHub-controlled release asset hosts.
- Update checks may run at startup and on user request. Never download or install an update automatically.
- Do not add telemetry, analytics, crash uploads, tracking, external APIs, or background data uploads.
- Do not add external driver downloads. PawnIO must be installed separately by the user.
- Keep update HTTP requests direct; do not use system proxies or custom proxy routes.
- Local process and network-connection monitoring must remain local.

## Security and releases

- Never commit secrets, signing keys, passwords, tokens, or private certificates.
- Never request or expose the user's private signing key. Only the public key may be committed.
- Do not replace a configured update public key without explicit owner approval; the initial REVO key must be generated and controlled by the owner.
- Release artifacts must be signed with REVO-owned keys; never reuse upstream signing keys.
- Do not publish or push version tags/releases without an explicit user request.
- Do not remove required license, copyright, attribution, or source-disclosure notices.

## Development

- Target Windows 10 22H2 and Windows 11, x64 first.
- Keep the desktop app usable offline; only update checks require GitHub.
- Run formatting, build, and relevant tests before merging changes to main.
- Keep changes on the integration branch until CI passes and the owner approves merging.
