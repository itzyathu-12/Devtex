# DEVTEX Desktop — Native Rust experiment

This folder's default development commands launch the native Rust application in `apps/devtex-native`. They do not start Electron, Vite, Node.js, or a WebView renderer.

## Requirements

- Rust stable toolchain with Cargo
- Windows desktop build prerequisites required by eframe/winit

## Commands

Run from this directory:

```powershell
npm install
npm run dev
```

The npm package intentionally has no runtime or development dependencies. `npm install` does not install Electron.

Equivalent direct Cargo commands from the repository root:

```powershell
cargo run -p devtex-native
cargo build --release -p devtex-native
cargo test --workspace
```

## Migration status

The native Rust application is an experimental foundation. Workspace inspection and basic Git status are connected. The previous Electron and Tauri implementations remain in the repository as migration references; they are not launched by this folder's `dev`, `start`, or `build` scripts.

GitHub, full Git workflows, AI providers, project analysis, testing, reports, and the IDE still require Rust implementations and regression tests. Do not treat this branch as feature-complete.
