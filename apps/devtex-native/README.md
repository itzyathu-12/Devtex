# DEVTEX Native

The native desktop experiment is a Rust application using egui/eframe and the shared `devtex-core` crate.

## Current scope

- Native Rust window and navigation.
- Local workspace validation through the shared core.
- Local Git status through the shared core.
- No embedded browser, Node.js runtime, API keys, or network access in this prototype.

## Build

From the repository root:

```powershell
cargo run -p devtex-native
cargo test -p devtex-native
```

This is a migration foundation, not feature parity. Projects, full Git workflows, AI providers, GitHub integration, analysis, testing, reports, and settings still need deliberate Rust ports and regression tests before the old desktop/IDE implementations can be removed.
