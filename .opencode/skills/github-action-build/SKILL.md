---
name: github-action-build
description: Use when building or changing the Windows OpenCode Rune desktop app in GitHub Actions on this fork, triggering the desktop-fork workflow, or downloading its build artifacts without a local Windows toolchain.
---

# GitHub Action Build

Build OpenCode Rune for Windows on GitHub-hosted runners instead of setting up a local Windows Rust/MSVC environment.

## Workflow

The committed YAML files are the source of truth; update them with the skill when behavior changes:

- `.github/workflows/desktop-fork.yml` — manual `workflow_dispatch` entry point (`version`, `channel`) calling `_build-desktop.yml` for Windows.
- `.github/workflows/_build-desktop.yml` — fork-adjusted build: `windows-2025` runner and Windows packaging that bundles `opencode-cli.exe` and emits the unsigned setup EXE, `.zip`, and `.tar.zst`.

Do not rely on upstream `release.yml` from a fork: its `plan` job is gated to `anomalyco/opencode`, and signing/publish jobs need upstream Azure/AWS/release-environment secrets.

## Running a build

1. Push the desired commit to `dev` on the fork (`origin`).
2. In GitHub, open **Actions → desktop-fork → Run workflow**, select `dev`, and run it (or `gh workflow run desktop-fork.yml --ref dev`).
3. When the `windows / build (x64)` and `build (arm64)` jobs finish, download the `build-desktop-windows-x64` / `build-desktop-windows-arm64` artifacts within 7 days.

## Notes

- `windows-2025` is a standard GitHub-hosted runner; it is free for public repositories and already includes Rust/rustup, MSVC, and the Windows SDK. The workflow installs the repo-pinned Rust toolchain.
- Builds are unsigned, so Windows SmartScreen will warn on first launch.
- The `dev` channel uses bundle ID `ai.opencode.desktop.dev`, so it can replace an existing official OpenCode Dev install.
