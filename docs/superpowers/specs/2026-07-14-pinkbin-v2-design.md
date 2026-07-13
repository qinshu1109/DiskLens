# Pinkbin V2 Design

## Scope

Pinkbin V2 is a Windows-first disk analyzer and safe cleanup desktop app. It keeps the existing Rust scanner, scaffold, executor, advisor, and Tauri layers, replaces the three-column pink UI with the supplied light two-pane reference, and does not add account, cloud sync, telemetry, or permanent deletion.

## Chosen approach

Extend the existing code in place. The scanner remains the source of filesystem truth; the Tauri backend owns scan indexes, secrets, deterministic safety rules, cleanup operations, and undo state; React renders summaries and sends explicit user intent. This is smaller and safer than either a frontend-only facade or a backend rewrite.

## Scan architecture

- The compatibility walker attributes each file only to its direct parent, records directory parent/child relationships during that same walk, then rolls totals upward once in depth-descending order.
- Top-K file retention is bounded while scanning; initial desktop scans retain directory summaries rather than normal file leaves.
- `ScanOptions.cancelled` allows the Tauri `cancel_scan` command to stop compatibility scans.
- `ScanStats` includes the MFT fallback reason and phase timings. The UI names compatibility mode and never presents a failed MFT attempt as a fast scan.
- Tauri stores a directory-only `ScanIndex`. `scan_path` returns the root summary plus a first page; `list_directories` supplies searched/sorted pages without sending a giant `Node` tree.

## Frontend architecture

- `PROJECT_NAME` is one constant.
- The shell follows the two references: toolbar, one capacity strip, virtualized directory table at roughly 65%, inspector at roughly 35%, and a fixed cleanup bar.
- The inspector has directory and AI tabs. AI output is rendered into fixed fields; plain text is the safe fallback when JSON parsing fails.
- A development-only `?demo=1` state supplies deterministic rows, AI advice, and an open-settings variant. Production always starts from backend scan data.
- Virtualization uses fixed row height and native scrolling; no new UI framework or table dependency is introduced.

## AI and secret boundary

- Non-sensitive Base URL, model, style, and timeout live in the app data JSON file.
- The API key lives in Windows Credential Manager. The frontend receives only `has_api_key`; it never loads an existing key back into JavaScript and never stores it in `localStorage`.
- OpenAI-compatible is the visible default. Existing provider protocol support remains in Rust without expanding the modal.
- Requests contain only `DirectoryEvidence`: path, size, count, extensions, modified time, related application, sample paths, and known cleanup scopes.
- Deterministic protected-path rules override model output. AI can propose a scope but cannot execute cleanup.

## Cleanup safety

- The execution boundary rejects permanent delete and protected roots before preview or execution.
- A cleanup plan contains normalized paths, expected bytes, protection results, and an operation ID.
- Execution sends accepted items to the Windows Recycle Bin, records per-item success/failure, refreshes disk capacity, and exposes history.
- Undo is supported for test/quarantine records and by opening the Windows Recycle Bin for recycle records; no response claims a programmatic recycle-bin restore if Windows does not expose one reliably.
- Automated destructive tests create and operate only inside dedicated temporary directories.

## Verification

- Rust: fmt, clippy with no new warnings, workspace tests.
- Frontend: Node built-in unit tests for pure state/safety logic, TypeScript, eslint, production build.
- Functional: temporary directory scan, search/page, protection, preview, recycle substitute, result refresh, and undo restoration.
- Visual: 1536×960 and 1280×720, two screenshot/fix rounds against both supplied references.
- Packaging: Tauri release build, installer hash, launch smoke, and final artifact report.

