---
name: linux-cross-dev
description: Use when cross-compiling, running, or testing the Windows OpenCode Rune desktop app from WSL/Linux with Podman, the committed docker/Dockerfile, or docker/Makefile.
---

# Linux Cross Dev

Cross-compile `packages/desktop` for Windows from Linux/WSL inside Podman, then run and inspect the resulting `.exe` on the Windows host.

## Workflow

Because this codebase is large, delegate all code exploration to subagents. When assigning a follow-up task, prefer a subagent whose existing context is relevant.

Use the committed files as the source of truth; do not set up a separate Windows Rust/MSVC toolchain or edit `packages/desktop/.cargo/config.toml`:

- `docker/Dockerfile` — Ubuntu cross image with Rust, clang/lld, Zig and cargo-xwin
- `docker/Makefile` — image, container, build, run, snapshot and cleanup targets

Run from the repository root:

```sh
make -f docker/Makefile image     # build image (cached after first run)
make -f docker/Makefile up        # create/start persistent container
make -f docker/Makefile build     # cargo xwin build dev-fast
make -f docker/Makefile snap SCENE=session
make -f docker/Makefile run
```

The container is `opencode-win-cross`; the image is `localhost/opencode-win-cross:latest`. Cargo and cargo-xwin caches live in the `opencode-win-cache` volume, so a cold build downloads dependencies and the MSVC SDK once.

## Testing

- **Fast visual check:** `snap` renders a fixture scene headlessly to `packages/desktop/target/win-<scene>.png`. Use this first for UI changes; it takes under a second after the build. Snapshots do not cover hover-only toolbars, footers, menus, or focus states.
- **Live window:** `run` launches the Windows app. Pass `--dirs-root=D:\...` (via `ARGS` or `RUN_ARGS`) so tests use an isolated profile and do not collide with an already-running OpenCode instance. The launch shell task stays alive until the window closes (also with PowerShell `Start-Process`), so start it in the background and then poll in separate foreground calls (`Get-Process opencode-desktop` for a new PID/handle or `list_windows`) until the window appears before taking screenshots or interacting. Do not block waiting for the launch task to finish.
- **Demo after feature work:** after implementing a user-visible feature, launch an isolated interactive demo window and leave it open for the user, with a short note on what to try. Use `--fixture <fixture.json> --scene <scene>` (with a Windows path) when the feature does not need a live server; a plain `--live` launch without a service shows an empty shell. Headless snapshots verify rendering, not hover or input.
- **GUI checks:** use the computer-use tools to inspect and interact with the visible window; load the `computer-use` skill before driving it.
- **Live startup:** the live window can take roughly 30 seconds to show its first frame on Windows; headless `snap` is fast.
- **Plugin loop:** debug builds embed plugins and accept `--plugin-dir` + `--plugin-hot`; the Makefile translates the repo's `plugins/` path for Windows. Editing JS plugins needs no Rust rebuild.

Pass Windows paths to Windows file arguments. Makefile targets already translate fixture, snapshot and plugin paths with `wslpath`; if invoking the `.exe` directly, translate paths yourself.

## Release build and install

The shipped Windows app uses the thin layout: `opencode-desktop.exe` loads `opencode-desktop.dll`. Match the installed app's channel and version: they compile its Windows AppUserModelID, and a mismatched rebuild can show a generic taskbar icon until the Shell refreshes. Read `install.json` for the channel and the backup DLL's version, then build the full-feature library and thin loader with `release-thin` (or the matching release profile), not the dev-fast standalone executable:

```sh
VERSION=0.0.0-dev-NNNN   # match the installed DLL's FileVersion
podman exec \
  -e OPENCODE_RUNE_BUILD_CHANNEL=dev \
  -e OPENCODE_RUNE_VERSION="$VERSION" \
  -e OPENCODE_RUNE_BUNDLE_ASSETS=1 \
  -e OPENCODE_RUNE_EMBED_PLUGINS=1 \
  opencode-win-cross cargo xwin build --locked \
  --target x86_64-pc-windows-msvc --profile release-thin -p opencode-desktop-library
podman exec \
  -e OPENCODE_RUNE_BUILD_CHANNEL=dev \
  -e OPENCODE_RUNE_VERSION="$VERSION" \
  -e OPENCODE_RUNE_BUNDLE_ASSETS=1 \
  -e OPENCODE_RUNE_EMBED_PLUGINS=1 \
  opencode-win-cross cargo xwin build --locked \
  --target x86_64-pc-windows-msvc --profile release-thin -p opencode-desktop-thin
```

Stage the installed layout under the gitignored target directory, smoke-test it headlessly, then install it:

```sh
stage=packages/desktop/target/win-release-replacement
rm -rf "$stage" && mkdir -p "$stage/i18n"
cp packages/desktop/target/x86_64-pc-windows-msvc/release-thin/opencode-desktop-thin.exe "$stage/opencode-desktop.exe"
cp packages/desktop/target/x86_64-pc-windows-msvc/release-thin/opencode_desktop_app.dll "$stage/opencode-desktop.dll"
cp -r packages/desktop/target/x86_64-pc-windows-msvc/release-thin/i18n/. "$stage/i18n/"
```

Before replacing an installed app, close its windows and wait until no `opencode-desktop` process remains; `Stop-Process` is asynchronous and the exe stays locked while shutting down. Preserve only one backup of the original OpenCode release as `OpenCode Rune.original-opencode` beside the install directory; if it already exists, do not create another backup. Drop intermediate build backups instead of keeping them, and never back up user data or profiles — the fork only patches UI and preserves upstream data formats. Replace `opencode-desktop.exe`, `opencode-desktop.dll`, and the files inside `i18n/` directly:

```powershell
$ErrorActionPreference = "Stop"
$app = Join-Path $env:LOCALAPPDATA "Programs\OpenCode Rune"
$original = "$app.original-opencode"
$src = "\\wsl.localhost\<distro>\<repo>\packages\desktop\target\win-release-replacement"
Get-Process opencode-desktop -ErrorAction SilentlyContinue | Stop-Process -Force
for ($i = 0; $i -lt 40; $i++) {
  if (-not (Get-Process opencode-desktop -ErrorAction SilentlyContinue)) { break }
  Start-Sleep -Milliseconds 250
}
if (Get-Process opencode-desktop -ErrorAction SilentlyContinue) { throw "opencode-desktop still running" }
if (-not (Test-Path -LiteralPath $original)) {
  Copy-Item -LiteralPath $app -Destination $original -Recurse -Force
}
Copy-Item "$src\opencode-desktop.exe" "$app\opencode-desktop.exe" -Force
Copy-Item "$src\opencode-desktop.dll" "$app\opencode-desktop.dll" -Force
Copy-Item "$src\i18n\*" "$app\i18n" -Force
Start-Process (Join-Path $app "opencode-desktop.exe")
```

Keep other installed files such as `opencode-cli.exe` and `install.json` unchanged. Verify that the smoke snapshot is produced, installed hashes match the staged files, and the installed process starts after replacement.

## Notes

- Build artifact: `packages/desktop/target/x86_64-pc-windows-msvc/dev-fast/opencode-desktop.exe`.
- Run builds through the Makefile. Invoking `cargo` directly inside the container bypasses the configured cross-build environment and can produce misleading native-dependency failures.
- Do not run `rustfmt` on a module root such as `lib.rs` unless the workspace is known to be globally rustfmt-clean; it recursively formats submodules and can create unrelated diffs. Check `git diff --stat` after any formatter run.
- Keep temporary dependency checkouts outside tracked paths and remove them before handoff.
- The image configures cargo-xwin, Zig's MSVC translate-c/libc paths, and clang-cl include ordering; change those in `docker/Dockerfile`, not in the repo Cargo config.
- For a line-numbered debug build, override `PROFILE=dev` on the Makefile. Normal iteration uses `dev-fast`.
- After changing the Dockerfile, rebuild the image and recreate the container (`rm` then `up`).
- Verification is build + run/snapshot/GUI inspection; this workspace has no automated tests.
