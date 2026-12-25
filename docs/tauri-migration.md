# Tauri migration

## Current architecture

- `crates/devtex-core`: UI-independent Rust functionality shared by the CLI and both native app shells.
- `crates/devtex-cli`: native Rust CLI.
- `devtex-desktop/src-tauri`: Tauri 2 Desktop runtime.
- `Devtex-IDE/src-tauri`: Tauri 2 IDE runtime.
- `devtex-desktop/src/renderer` and `Devtex-IDE/src/renderer`: existing HTML/CSS/TypeScript interfaces, retained rather than rewritten.
- The Electron Desktop, Electron IDE, and legacy Node CLI remain as compatibility fallbacks during the migration.

## Run locally

Install stable Rust, Node.js 22+, and the Tauri 2 platform prerequisites (WebView2 and Microsoft C++ Build Tools on Windows).

Desktop, from `devtex-desktop/`:

```bash
npm install
npm run tauri:dev
```

IDE, from `Devtex-IDE/`:

```bash
npm install
npm run tauri:dev
```

The original Electron development commands remain available.

## Validation

From the repository root:

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
```

Each app's Tauri renderer can be built independently with `npm run tauri:build:ui` from its app directory. GitHub Actions validates the Rust workspace on Windows and Ubuntu and builds both Tauri frontends.

## Migration status and remaining parity

The shared core currently provides workspace inspection, safe project-relative path resolution, shallow directory listing, and basic Git status. The native CLI exposes `doctor`, `inspect`, and `status`. Both Tauri runtimes have Rust command boundaries; the IDE renderer has a Tauri invoke bridge for workspace and file operations.

**The migration is not yet feature-complete.** The Desktop renderer still depends on its Electron preload API for Git staging/branch/sync, GitHub OAuth and repository management, encrypted provider credentials, AI chat, project persistence, diagnostics, and settings. Those capabilities must be ported into Rust commands and secure Tauri plugins, then connected through a Desktop bridge. The IDE's editor features also need regression testing under Tauri.

Do not delete Electron sources, legacy Node CLI files, or existing generated assets until feature parity is demonstrated by tests and release builds. Benchmark release binaries on representative hardware before making memory/CPU claims.

## Security constraints

- Keep API keys and OAuth client secrets out of the renderer and source control.
- Use OS-backed credential storage for provider and GitHub tokens.
- Validate all project-relative paths in Rust; never expose arbitrary shell execution to renderer code.
- Apply explicit command allowlists and narrow Tauri capabilities.
- Keep file-size limits and test path traversal/symlink handling.
