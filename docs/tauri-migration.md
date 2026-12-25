# Tauri 2 migration

## Goal and compatibility rule

Move the Desktop and IDE runtime from Electron/Electron Vite to Rust + Tauri 2 without redesigning or removing the existing HTML, CSS, TypeScript UI, workflows, settings, or project data.

Tauri continues to render the existing web UI in the operating system WebView. The migration replaces Electron's main process, preload bridge, IPC, and Node-only runtime services with Rust commands and narrowly scoped Tauri plugins. It is not a rewrite of the UI as native Rust widgets.

**Electron is temporary migration scaffolding only; it is not part of the target architecture.** Keep it available only while required parity is being implemented and verified. Once the Tauri implementation passes the full validation gates, remove Electron source, dependencies, build configuration, and obsolete compatibility paths from this branch. Do not ship an Electron fallback in the completed product.

## Current architecture

- `crates/devtex-core`: shared UI-independent Rust foundation.
- `crates/devtex-cli`: native Rust CLI foundation.
- `devtex-desktop/src-tauri`: Tauri 2 Desktop shell and Rust command boundary.
- `Devtex-IDE/src-tauri`: Tauri 2 IDE shell and Rust command boundary.
- `devtex-desktop/src/renderer` and `Devtex-IDE/src/renderer`: existing UI, retained as the frontend.
- Electron Desktop and Electron IDE are temporary reference implementations during migration. The final Desktop and IDE products must run on Rust + Tauri only. The Rust CLI remains a separate native CLI product.

## Desktop API parity contract

The existing Desktop preload exposes the following capabilities. Every item must have an equivalent typed Tauri bridge and Rust implementation before Electron Desktop can be retired.

### Source control

- `getGitStatus`, `getGitDiff`
- `stageGitFiles`, `unstageGitFiles`, `commitGitChanges`
- `switchGitBranch`, `syncGitRepository`
- `setGitRemote`, `initializeGitRepository`

Preserve the current status data contract: repository root, current branch, upstream, ahead/behind counts, detached state, changed files, local and remote branches, recent commits, and remotes. Keep safe argument-vector process execution (never shell interpolation), path validation, timeouts, and GitHub credential handling. Regression tests must cover ahead/behind, branch enumeration, staged/unstaged diffs, fast-forward-only pull, and remote sync.

### GitHub

- `connectGitHubRepositories`, `connectGitHubWithToken`, `disconnectGitHubRepositories`
- `getGitHubRepositories`, `getGitHubProfile`, `createGitHubRepository`
- `cloneGitHubRepository`, `openGitHubRepository`
- `onGitHubConnectionChanged`, `onAuthCallback`, `openExternal`

Preserve device authorization, token authentication, refresh/expiry handling, profile and repository listing, repository creation and cloning, and connection-state notifications. Move tokens to OS-backed secure storage; do not expose secrets to the renderer or log them. Keep external navigation restricted to validated HTTPS destinations and preserve the `devtex://auth/callback` flow.

### AI providers and chat

- `getAIStatus`, `setAIProvider`, `saveAIKey`, `removeAIKey`
- `setAIModel`, `testAIConnection`, `sendAIChat`

Preserve Gemini, Groq, and OpenAI provider selection, per-provider model settings, credential status, connection tests, chat modes, structured response/error handling, and project-context enrichment. Provider requests and credentials belong in Rust services; API keys must never be persisted in renderer localStorage.

### Projects, file edits, and analysis

- `getProjects`, `chooseAndAddProject`, `removeProject`
- `readProjectFile`, `applyProjectFileEdit`
- `getRepoOrganizerContext`, `applyRepoOrganization`
- `scanProjectForBugs`, `getIgnoredBugs`, `ignoreBug`, `unignoreBug`

Preserve registered-project boundaries, project persistence, folder selection, review-before-write behavior for AI edits, repository organizer operations, heuristic/AI bug scanning, and ignored-bug state. Validate canonical paths and symlink boundaries in Rust. Keep file-size limits and do not allow arbitrary command execution from renderer input.

### Settings and runtime

- `getRuntimeInfo`, `getPreferences`, `savePreferences`

Preserve existing preference fields, defaults, migration of existing user settings, runtime diagnostics, and non-sensitive integration status. Never overwrite or discard existing user configuration during first Tauri launch.

## IDE parity contract

Keep the current editor, explorer, tabs, dirty-state/save behavior, language presentation, command palette, output panel, preferences, workspace selection, and file creation. The existing Tauri bridge already covers workspace open/tree/root and file read/write/create. Add regression coverage for the complete renderer workflow, including nested folders, unsaved tabs, save/reopen, preferences, and error states.

## Shared Rust service boundaries

Recommended shared-core modules:

- `workspace`: canonical project roots, safe relative paths, shallow directory reads, file read/write/create.
- `git`: typed status/diff models and validated Git operations.
- `github`: OAuth/device flow, repository/profile operations, validated clone/open.
- `credentials`: OS-backed keychain/credential-store abstraction.
- `ai`: Gemini/Groq/OpenAI adapters, model selection, request limits and normalized errors.
- `project_analysis`: project context, reviewed file edits, repository organization and bug scanning.
- `settings`: versioned persisted preferences and migration.
- `diagnostics`: runtime and integration status without exposing secrets.

Tauri command handlers should be thin adapters over these services. The CLI should call the same shared core rather than maintain a second implementation.

## Local development

Install stable Rust, Node.js 22+, and Tauri 2 platform prerequisites (WebView2 and Microsoft C++ Build Tools on Windows).

From `devtex-desktop/`:

```bash
npm install
npm run tauri:dev
```

From `Devtex-IDE/`:

```bash
npm install
npm run tauri:dev
```

Electron commands are temporary migration tooling only. They must be removed after Tauri parity and validation are complete; they are not supported launch paths for the final release.

## Validation gates

From the repository root:

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
```

For each frontend, run its Tauri UI build and TypeScript checks. On Windows, validate both Tauri release bundles and exercise the actual app workflows. Do not claim feature parity based only on a successful Rust compile or a window opening.

Before removing all Electron scaffolding from this branch, require:
1. Every API in the parity contract is implemented and connected.
2. Desktop and IDE regression tests pass against Tauri.
3. Existing user settings and project registrations survive migration.
4. GitHub OAuth and AI credentials use secure OS storage.
5. Windows release builds and installer/uninstaller flows pass.
6. Resource comparisons are measured on the same hardware and workloads.

## Current status (not feature-complete)

The shared core currently provides workspace inspection, safe project-relative path resolution, shallow directory listing, and basic Git status. The native CLI exposes its initial diagnostic/workspace commands. Both Tauri shells exist; the IDE has a basic workspace/file bridge.

The Desktop Tauri shell does **not** yet implement the complete Desktop API parity contract above. The legacy Electron Desktop currently contains the remaining reference implementations for Git workflows, GitHub, AI providers, project persistence, project analysis, bug scanning, and settings. The IDE also needs end-to-end Tauri regression tests. This document defines the work required; it does not assert those features have already been ported.

## Security constraints

- Keep API keys and OAuth tokens out of renderer state, localStorage, and source control.
- Use OS-backed credential storage and never log credential values.
- Validate canonical project paths and symlink boundaries in Rust.
- Use argument vectors with explicit allowlists; never interpolate user input into shell commands.
- Keep Tauri capabilities and plugin permissions narrow.
- Preserve explicit user approval before AI-generated file changes are written.
