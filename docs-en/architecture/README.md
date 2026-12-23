# Architecture

This page outlines REVO's layers, directory responsibilities, and data flow.

REVO is a native Windows (x64 and ARM64) application. `revo-core` reads system data, `revo-app` schedules sampling and manages settings, and `src-gpui` renders the interface inside the desktop process with GPUI Kit. For GPUI platform boundaries, see [GPUI Development](../development/gpui.md).

## Directories and Responsibilities

Each directory has the following responsibilities:

| Directory | Responsibility |
| --- | --- |
| `crates/revo-core` | Domain models, native Windows data collection, history recording, and system actions |
| `crates/revo-service` | Optional privileged service, fixed sensor modules, and Task Manager helper executables |
| `crates/revo-app` | Use-case orchestration, port boundaries, sampling scheduling, settings, UI preferences, task launching, and installer helpers |
| `crates/revo-view-logic` | Pure UI logic independent of GPUI, OS interfaces, and `revo-app` |
| `crates/revo-update-signature` | ML-DSA-65 post-quantum signatures for updates: client verification and signing tool generation |
| `src-gpui` | GPUI views, window lifecycle, system tray, shortcuts, platform adapters, and updates |
| `resources` | Application metadata, icons, themes, animation parameters, and hardware metric definitions |
| `tools` | Standalone window-capture probe and release signing tools |

`crates/revo-view-logic` contains process rows and grouping, process columns, visibility filters, UI preferences, regional formatting, history series bucketing, disk health sheet layout, monitor projections, and taskbar monitor layout. The `revo-core` domain layer, `revo-view-logic`, and `revo-app` form a cross-platform clean dependency closure verified by compilation checks against the `aarch64-apple-darwin` target.

## Data Flow

The sampling thread chooses its interval based on foreground, minimized, or tray state and produces an immutable `Arc<Snapshot>` passed directly to the UI layer. The view model organizes process groups and trees with zero-copy indices rather than serializing JSON or cloning process rows on every tick, while preserving the current sort order and row selection; connection lists and full rows for automatic column width measurement are prepared on background threads. Charts use sample timestamps, and animations render on the display cadence.

## System Operations and Permissions

File-lock queries and process actions are dispatched by the host to worker threads. Process actions verify both PID and creation time before modifying a process. Sensor readings that require kernel privileges are obtained through the privileged service and fixed PawnIO modules, with missing values marked as unknown.
