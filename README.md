# REVO TASK MANAGER

A modern Windows task manager for Windows 10 (22H2+) and Windows 11.

REVO is a modified derivative of the open-source Argus project. It is
distributed under AGPL-3.0-or-later. Required original copyright notices,
the full license, and third-party notices are retained.

## Network and privacy

- Process, hardware, history, and connection data are processed locally.
- No usage telemetry, advertising trackers, or automatic crash uploads.
- Update checks use this repository's GitHub Releases only.
- Update checks may run at startup and can also be started manually.
- Release installers are not downloaded or installed automatically.
- The optional PawnIO driver is never downloaded by REVO; install it separately
  if kernel sensor readings are required.
- The app does not contact the former Argus website, mirrors, proxies,
  community servers, or analytics services.

## Build

See the Windows build guide in docs/development/README.md.
Primary build command:

    node scripts/build.mjs --arch x64

## Legal notices

See LICENSE, THIRD-PARTY-NOTICES.txt, and NOTICE.md.
