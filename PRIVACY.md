# REVO TASK MANAGER — Privacy and network policy

REVO processes process, hardware, performance, connection, settings, and
history information locally on the Windows computer. It does not include
usage telemetry, advertising trackers, analytics beacons, or automatic
crash-report uploads.

## Permitted network activity

The installed application is limited to GitHub update checks for this repository:
https://github.com/rafathamed/REVO-TASK-MANAGER

When automatic checking is enabled, REVO checks after startup and periodically.
The user can also start a check manually. GitHub receives ordinary request
metadata such as the computer's public IP address, request time, requested
release resource, and application user-agent. REVO does not upload process
lists, hardware inventories, settings, history, file paths, or diagnostic logs.

The update check reads a release manifest and signed release notes. It does
not automatically download or install the release installer. The user must
open the GitHub release page and choose to download; installation is also
started by the user.

Release asset redirects are restricted to HTTPS GitHub-controlled hosts:
github.com and *.githubusercontent.com.

## Disabled network activity

- No Argus upstream website, update mirror, or proxy.
- No Discord, Telegram, QQ, analytics, telemetry, or crash-report endpoints.
- No automatic PawnIO driver download. Kernel sensor support requires a
  compatible PawnIO driver installed separately by the user.
- No background upload of local monitoring data.

Opening the repository or release page is a user-initiated action in the
default browser, not a background connection made by REVO.

## Local data

Settings, preferences, history, and diagnostics are stored in the current
Windows user's local application-data folders. They are not sent to REVO
servers; REVO does not operate a telemetry server.
