<div align="center">

<img src="apps/desktop/src-tauri/icons/128x128.png" alt="DiskLens" width="96" height="96">

# DiskLens

**See what uses your disk. Clean with confidence.**

A local Windows disk analyzer and safety-focused cleanup tool built with Rust, Tauri, and React.

[![License](https://img.shields.io/badge/License-MIT-2563EB.svg)](LICENSE)
[![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB.svg)](https://tauri.app)
[![Platform](https://img.shields.io/badge/Windows-10%20%7C%2011-64748B.svg)](#build)

**[简体中文](README.md) | English**

</div>

## Capabilities

- Fast NTFS MFT scanning with an explicit filesystem-walk fallback.
- Paged navigation through folders and files, including breadcrumbs, sorting, search, timestamps, and per-item errors.
- Deterministic risk assessment whose protection policy cannot be overridden by AI output.
- Per-directory, multi-turn OpenAI-compatible conversations persisted across application restarts.
- Backend-built directory evidence that sends metadata and sample paths, never file contents.
- Explicit cleanup scope review with measured sizes; no guessed reclaim ratios and no permanent-delete command.
- Honest recovery semantics: Recycle Bin operations are restored in Windows, while Quarantine operations can be restored from DiskLens history.

## Safety

- API keys are stored only in Windows Credential Manager under `DiskLens/AI/OpenAICompatible`.
- AI suggestions are references, not deletion authority.
- Protected system paths and user-content rules take priority over scaffolds, local heuristics, and AI.
- Cleanup execution remeasures paths and rechecks the protection policy.

## Build

Requirements: Node.js 20+, pnpm 9, stable Rust, Visual Studio Build Tools 2022, and WebView2.

```powershell
git clone https://github.com/qinshu1109/DiskLens.git
cd DiskLens
pnpm install
pnpm -C apps/desktop test
pnpm -C apps/desktop typecheck
pnpm -C apps/desktop lint
cargo test --workspace
pnpm tauri build
```

The Tauri build produces MSI and NSIS installers under `target/release/bundle/`. The packages are currently unsigned, so Windows may display a SmartScreen warning.

## Local data

DiskLens stores non-secret settings, chat sessions, cleanup history, and optional quarantine data under the Tauri application data directory. It does not migrate or read a legacy API key.

## License

[MIT](LICENSE). The license preserves the copyright notice for the code this project is based on while publishing DiskLens as an independently maintained repository.
