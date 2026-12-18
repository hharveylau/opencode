---
name: patch-features
description: Maintain this fork's Rune desktop features and keep them easy to rebase. Use when changing code colors, MLIR/shell highlighting, the response-footer agent prefix, SVG text rendering, agent-picker colors, or any fork-only integration; newly implemented patch features must be added to this skill.
---

# Patch Features

Fork-specific features are deliberately kept separate from upstream OpenCode internals. The goal is a small, predictable rebase surface, not an upstream-style implementation.

## Approach and principles

- **Fork-first ownership:** feature behavior lives in named `patch_features` modules. Core files contain only adapter calls and memo inputs.
- **Adapters over edits:** never put palettes, lexer rules, footer-label rules, or preference serialization in upstream-owned control flow.
- **Minimal, reviewable seams:** prefer one call over changing core control flow. Do not reformat or refactor unrelated core files.
- **One source of truth:** speed-scheme IDs, exact color values, MLIR role mapping, footer formatting, and settings keys live in fork modules and are described here.
- **Explicit divergence:** this fork intentionally keeps MLIR highlighting local instead of waiting for Rune upstream support. Record behavior changes and exit paths here.
- **Rebase-oriented change:** identify affected seam files before editing. A new integration point must be added to the map below and kept as small as possible.
- **Behavior-preserving isolation:** moving fork code must not alter rendering, persistence, cache invalidation, or interaction behavior unless documented here.
- **Default to upstream behavior:** code colors default to OpenCode theme syntax; agent footer labels disappear when a reply has no agent.
- **Atomic history:** keep feature behavior, isolation refactors, and documentation separate where practical.
- **Verify every rebase:** build, snapshot, launch an isolated demo window, and run guardrails after changing seams.
- **Document new features:** newly implemented patch features must be added to the feature inventory below and reflected in this skill's description.

## Feature inventory

### Markdown code colors

- Five global schemes: OpenCode, GitHub Light, GitHub Dark, Solarized Light, Solarized Dark.
- Every Markdown code toolbar has a **Code colors** picker. Changing one changes all blocks.
- Fixed palettes are copied exactly from `/home/harvey/opencode-web-monkeypatch/opencode-web-hud.user.js` (`HL_SHELL_TOKENS` order: primitive, string, constant, variable, keyword, type, comment, operator, property, punctuation), not chosen visually.
- Fixed schemes override code background, foreground, syntax colors, and toolbar fade background. OpenCode keeps active appearance-theme syntax colors.
- The preference is local to the Rune app (`codeColors` in Rune settings), not shared Desktop settings.
- Selection must invalidate row/code-frame memos and synchronize across windows, without re-lexing tokens.

### MLIR and shell highlighting

- Shell fences use Rune's built-in shell lexer with syntax spans preserved; `.shell_code` must not be restored because it drops token colors.
- MLIR uses the local scanner in `opencode_ui::patch_features` and the official LLVM MLIR scope mapping (comments, strings/escapes, constants, functions/operations, types, keywords, variables, punctuation).
- The local highlighter delegates all other languages to `Highlighter::builtin()`.
- **Known tradeoff:** using a custom highlighter disables Rune's built-in streaming/incremental path and some code-card memo shortcuts. If Rune adds MLIR upstream, move the scanner there and remove the local wrapper.

### Response-footer agent prefix

- The footer uses the agent on the reply step, bounded to the current turn: `Explain · model · duration · tok/s`.
- The label is the stored agent ID capitalized with `opencode_kit::model::capitalize`, matching the agent picker.
- The agent stays visible in narrow layout; model/variant may disappear.
- Agent changes are included in the footer memo hash. Missing/empty agent adds no separator.

### Agent picker solid fill colors

- Every agent gets Option C · Solid fill by its position in the picker's agent list, with no agent name or ID matching anywhere: position 0 = cyan, 1 = amber, 2 = violet, 3 = cyan again, and so on, wrapping every three agents. Custom agents past the built-ins continue the cycle.
- Fixed fill / ink pairs by palette darkness (`Pal::dark`), owned by the fork rather than theme assets:
  - Dark: palette[0] `#75D8CF` / `#06211F`; palette[1] `#EFB85A` / `#2A1904`; palette[2] `#BBA0F6` / `#21143D`.
  - Light: palette[0] `#0F7C75` / `#FFFFFF`; palette[1] `#A96505` / `#FFFFFF`; palette[2] `#6840B8` / `#FFFFFF`.
- The pill, compact tile, menu tiles/checkmarks, and narrow drawer all resolve the same picker-list position through `patch_features::agent_paint`.
- Expanded composer trigger: solid agent pill with ink label and chevron, preserving 28 pt ghost geometry, tooltip/keycaps, press-on-down and focus ring. Hover/press use the theme overlays; the open state uses the agent fill toned by the pressed overlay (never the neutral pressed grey). Model/effort/speed/project triggers stay neutral.
- Compact `agent_icon` trigger: solid agent-colored 28 pt tile with ink brain glyph; open state keeps the toned agent fill.
- Agent menus (regular popover and narrow/touch drawer): every agent row leads with an 18 pt (5 pt radius) agent-colored tile; selected rows keep the neutral row highlight and use the agent fill as their checkmark color.
- Ownership/seams: palette, `AgentPaint`, cycling paint and tile/open-fill helpers live in `crates/session-view/src/patch_features.rs`. Upstream adapter seams are small: `pickers/view.rs` (`agent_trigger`, `agent_position`, `trigger_button`, `wrap_button_face`, `agent_icon_face`, width hug, menu lead/check), `pickers/drawer.rs` (`menu` tile/check), `composer/mod.rs` (`ghost_with_tint` beside `ghost_with`), `opencode-ui/src/popover/mod.rs` (`Opt::check_color` consumed by `finish_option_row`), and the desktop toolbar's agent-ID handoff (`shell/view/composer/toolbar.rs`).
- Verification: `Composer/Agent colors` story covers Plan/Build/Explain/Custom menu variants (Custom wraps to palette[0]), compact tiles, and a narrow drawer; snapshot with `--playground 'Composer/Agent colors' --variant <name> --scheme dark|light`. Check hover, pressed, open, focus rings, and that other pickers are unchanged.

### SVG text rendering

- Rune's SVG text shaping is opt-in (`svg-text`); the desktop enables it and supplies fonts because `ImageCache` decodes SVGs without fonts.
- `crates/session-view/src/images/cache/svg/` owns text-element detection, appearance/CSS preprocessing (`preprocess.rs`), Windows font loading/cache (`fonts.rs`), result caching (`svg.rs`), and rasterization; `images/cache.rs` routes `decode_thumb` and `load_full` through it with the ordinary `ImageCache` path as fallback.
- Uses `Noto Sans SC` as the fallback family, static `Segoe UI` Regular/Semibold/Bold faces for weight hierarchy, and `Ubuntu Sans Mono` (regular/bold) for monospace, loaded from Windows system and per-user font directories.
- **Font cache invariant:** font faces are process-wide cached by the resolved face list plus `(path, length, modified)` fingerprint; 4-byte sfnt header probes are cached per metadata stamp and the loaded `Arc<[u8]>` faces are bounded (`2` sets / `48 MiB`). Unchanged fonts clone handles without re-reading ~20 MiB; missing/changed fonts resolve a new fingerprint/epoch and loaded sets are replaced LRU.
- **Result cache invariant:** each store/window owns one thread-safe `SvgCache` (shared with its `MdStore` and page workers by registering each `ImageCache` identity; never process-global for `Image` handles). Keys are `(content SHA-256, effective dark, target raster side, font fingerprint)`. Hits return the cached `Image` handle and natural dimensions before preprocessing, font byte loading, rasterization, or RGBA hashing. Entries are capped with active `16 MiB` / inactive tab-switch `12 MiB` / rest `4 MiB` hysteresis (`64` entries max); parked/no-surface stores clear it, and drops release Rune handles off the UI thread. Breakdown rows `app.media.svg_cache_meta` and `app.media.svg_fonts` report cache/font metadata and font bytes only; decoded pixels stay charged to Rune's image caches.
- **Natural dimensions invariant:** `images/sniff.rs` parses the root `<svg>` absolute `width`/`height` (unitless/`px`, ignoring XML/comments) with `viewBox` fallback, returning natural CSS pixels through `dimensions`/`PreparedImage.size`/`RefSlot.size`/Markdown sizing/budgets. SVG `thumbnail_size` uses those CSS dimensions directly (rasters keep the `/2` policy), so smaller thumbnails never shrink layout or aspect.
- **Thumbnail sizing invariant:** text SVG thumbnails rasterize at `min(requested target px, natural longest side × display scale)` (no upscaling tiny SVGs, 4096 cap); vector-only SVG thumbnails use Rune's off-thread `load_scaled` with the same effective target; lightbox/copy/drag full loads use Rune's default 2× intrinsic raster (`max_side = 0`). Cached raster targets are part of the key.
- The window's effective appearance flows through `opencode_ui::style::{set_dark,dark}`: desktop `palette_sync` sets `App::dark(cx)` (saved scheme resolved against System/contrast) and the standalone session-view story sets its `is_dark(cx)`. Page/markdown workers receive the dark bit captured at enqueue.
- `prepare_svg` unwraps matching top-level `@media (prefers-color-scheme: dark|light)` bodies in place (preserving cascade order), drops non-matching blocks, then resolves custom properties (`var(...)` with fallbacks) in `<style>` blocks, inline `style` attributes, and SVG attribute values such as marker `fill="var(--s-muted)"` (Rune rejects unresolved paint values and renders marker fills black). Variables are collected from the already-selected palette so dark/light values never mix.
- Rewrites only `font-family` generic family tokens (`monospace`/`ui-monospace` to Ubuntu Sans Mono, `system-ui`/`ui-sans-serif` to Segoe UI), never SVG text content.
- `MediaStore`/`MdStore` track the dark bit and font epoch: appearance changes retain only the active palette in the SVG cache, drop/demote decoded SVG entries (retaining encoded bytes), bump media/markdown versions so memoized rows rebuild, discard in-flight worker results rasterized for the old appearance/font epoch, and reload the open viewer's full-resolution image. Non-SVG images stay cached.
- Exit path: remove the local preprocessing and rasterization path if Rune's `ImageCache` gains app-supplied font support, CSS variables, and `prefers-color-scheme`.

### Currency symbol

- All UI USD formatting shows `￥` in place of `$`/`US$` without converting amounts or moving the locale's symbol position.
- `opencode_i18n::patch_features::usd_text` owns the replacement; the seams are `opencode_i18n::usd` and the USD branches of `opencode_plugin_runtime::i18n::currency`.
- Only formatted UI currency values change; user content, commands, and non-USD currencies are untouched.

### LaTeX display-block selection and copy

- Rendered display math keeps Rune's bitmap, with a transparent selectable TeX-source layer over the same box so drag-selection and copy include the source.
- Each display math block also shows a hover Copy button matching the code-block copy button (session timeline with copied tick feedback; Files Markdown preview with the fence copy look).
- `opencode_ui::patch_features::math_block` owns the visual/selectable content; host `patch_features` modules add the hover copy chrome. Per-document Markdown math renderer seams are installed only when a document may contain math in session Markdown and Files Markdown preview.
- Inline math already retains its source text and needs no wrapper.
- Selection styling is passed from the host palette; the extra `.selectable` call is listed in `scripts/cursor-allow.txt`.
- Exit path: remove the local wrapper and select the built-in math view directly if Rune makes display math text-backed upstream.

## Discover ownership and seams

Do not store a static file list here. Derive it from the contiguous fork commit range by comparing author email with the latest commit:

```sh
me=$(git log -1 --format=%ae HEAD)
base=$(git log --format='%H%x09%ae' HEAD |
  awk -F '\t' -v me="$me" '$2 != me { print $1; exit }')
git diff --name-status "$base"...HEAD
```

The first commit whose author email differs from `HEAD` is the upstream commit immediately before the fork's patch commits. Do not use `origin/dev` or `merge-base`; the remote points to the fork repository and can move independently.

For uncommitted work, compare the working tree with the same base:

```sh
git diff --name-status "$base"
```

Regenerate this list after every rebase. Files named `patch_features.rs` are fork-owned implementation; all other changed files are upstream files containing fork seams and are the expected conflict surface.

## Rebase checklist

1. Preserve fork commits and inspect the new upstream versions of every core seam file before resolving conflicts.
2. Reapply the one-call seams; move detail back into `patch_features` modules instead of expanding core edits.
3. Check renamed/moved Rune types: `SyntaxTheme`, `Highlighter`, `Pal`, `MarkdownStyle`, `TimelineHost`, `Settings`, and `App::change_settings`.
4. Reconfirm code-frame keys, row look stamps, footer signatures, and settings synchronization still include fork values.
5. Update this file whenever a seam, behavior, or invariant changes.

## Verification

- Build through the committed cross-build Makefile; do not invoke Cargo directly in the container (it bypasses the cross-build environment).
- Run the headless session snapshot.
- Launch an isolated interactive fixture window (`--dirs-root` plus `--fixture` and `--scene`) for the user; snapshots cannot show hover-only toolbars, popups, or footers.
- Check all five schemes, copy/wrap behavior, persistence, MLIR/shell token colors, footer prefixes, agent changes, and narrow layout.
- Run desktop guardrails. This workspace has no automated tests; stories/fixtures and visual verification are the checks.
- Build a release thin app (`opencode-desktop-library` DLL plus `opencode-desktop-thin` EXE) only after verification passes.
