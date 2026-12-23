# REVO TASK MANAGER

A modern Windows task manager for Windows 10 (22H2+) and Windows 11.

REVO is a modified derivative of the open-source Argus project. It is
distributed under AGPL-3.0-or-later. Required original copyright notices,
the full license, and third-party notices are retained.

## Network and privacy

- Process, hardware, history, and connection data are processed locally.
- No usage telemetry, advertising trackers, analytics beacons, or automatic crash uploads.
- The updater checks this repository's GitHub Releases only.
- Checks can run automatically after startup and manually from Settings.
- Release installers are never downloaded or installed automatically.
- The first signed REVO release requires a REVO-owned signing key. See
  SIGNING_SETUP.md; no upstream signing key is reused.
- The optional PawnIO driver is never downloaded by REVO; install it separately
  if kernel sensor readings are required.
- The installed app does not contact the former Argus website, mirrors,
  proxies, community servers, or analytics services.

## Build

See the Windows build guide in docs/development/README.md.
Primary build command:

```powershell
node scripts/build.mjs --arch x64
```

See NETWORK_AUDIT.md for the network review and its validation limits.

## Legal notices

See LICENSE, THIRD-PARTY-NOTICES.txt, and NOTICE.md.
