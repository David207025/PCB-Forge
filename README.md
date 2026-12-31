# PCB-Forge

A comprehensive, developer-centric documentation toolchain for hardware and PCB engineers. **PCB Forge** integrates a **VS Code extension**, a **native Rust backend (`pcbfapi`)**, automated **KiCad CLI** exports, and an in-memory **Typst** compilation engine to generate publication-grade PDF documentation, manufacturing packets, and schematic sheets directly from your EDA project files.

**Note:** The current repository status is for the new implementation of PCB-Forge. Commits of past versions have been removed due to incompatibility issues between versions, as well as complete folder restructuring.

---

## Architecture Overview

The PCB Forge monorepo is structured into three primary components:

```
PCB-Forge/
├── pcbfapi/                   # Native Rust background daemon & HTTP server
│   ├── src/
│   │   ├── main.rs            # Axum HTTP server (port 47210), CLI subcommands & system tray
│   │   ├── access.rs          # KiCad detection, TCC permission checking & access requests
│   │   ├── service.rs         # Background daemon manager (launchd, systemd, Windows service)
│   │   ├── forge.rs           # KiCad CLI runner, asset caching & Typst compiler
│   │   ├── definitions.rs     # Typst World implementation & project schema models
│   │   └── tray.rs            # Native macOS / Windows system tray icon & menu
│   └── typst/                 # Vendored Typst packages (e.g., cmarker plugin)
│
├── extension/                 # VS Code extension (TypeScript)
│   ├── src/extension.ts       # Extension entry point, daemon connector & webview provider
│   ├── web-ui/                # Modern React + Vite frontend for template & project editing
│   └── package.json           # Extension manifest & configuration
│
├── docs/                      # Auto-generated Markdown documentation (pcbfapi.md, scripts.md)
└── scripts                    # Workspace build, release, and packaging utilities
```

### How It Works
1. **The API Daemon (`pcbfapi`)**: A secure, persistent background daemon process written in Rust. It runs independently of VS Code, auto-starts on boot (via macOS LaunchAgent, Linux systemd, or Windows startup), and exposes local loopback endpoints on `http://127.0.0.1:47210`.
2. **KiCad Access & Permissions (`pcbfapi/src/access.rs`)**: Automatically checks for `kicad-cli`, resolves permissions, isolates configuration to prevent macOS TCC sandboxing issues, and prompts the user with native OS dialogs if access to KiCad application files is required.
3. **The Extension (`extension/`)**: Seamlessly connects to the background daemon over the HTTP endpoint. Shows daemon connection status in the VS Code status bar and provides commands to manage the service and verify permissions.
4. **Asset Generation & Typst Compilation**: Hardware schematics, layer SVGs, markdown notes, and project metadata are exported via KiCad CLI and compiled in-memory to publication-grade vector PDFs.


## Service & Daemon Management

The `pcbfapi` binary can be installed and managed as a background service:

```bash
# Verify KiCad installation and prompt for access if permissions are missing:
pcbfapi check-access

# Service management (auto-starts from boot):
pcbfapi service install    # Register background daemon (macOS LaunchAgent / systemd)
pcbfapi service start      # Start daemon service
pcbfapi service stop       # Stop daemon service
pcbfapi service status     # Inspect daemon & service status
pcbfapi service uninstall  # Remove background service registration
```

### Homebrew Installation & Services
When installing via Homebrew, `pcbfapi` is automatically configured as a background service:
```bash
brew tap David207025/homebrew-pcb-forge
brew install pcbfapi
brew services start pcbfapi
```


## Subscripts Tutorial & Reference

The project includes several automation scripts at the repository root. Below is a detailed guide on what each script does and when to use it:

### 1. `scripts/deploy-extension.js` — Local Extension Development
* **Command:** `pnpm deploy` or `node scripts/deploy-extension.js`
* **What it does:**
  1. Runs `pnpm build` (which compiles `extension/web-ui` with Vite and compiles extension TypeScript with `tsc`).
  2. Runs `node scripts/package-extension.js` to create the `.vsix` installer package.
  3. Automatically executes `code --install-extension <path-to-vsix> --force` to install the newly built extension directly into your local VS Code.
* **When to use:** Whenever you make changes to the VS Code extension or webview and want to test them immediately in VS Code.

### 2. `scripts/package-extension.js` — VSIX Package Bundler
* **Command:** `pnpm package` or `node scripts/package-extension.js`
* **What it does:**
  1. Copies the built webview bundle from `extension/web-ui/dist/` into `extension/web/`.
  2. Invokes `@vscode/vsce package` with clean exclusions (ignoring node_modules, source TS files, and web-ui source code) to produce a lean `.vsix` file in the `build/` directory.
* **When to use:** When you need a clean `.vsix` bundle for distribution without installing it locally.

### 3. `scripts/update-version.js` — Monorepo Version Synchronizer
* **Command:** `node scripts/update-version.js <new-version>` (e.g. `node scripts/update-version.js 0.4.0`)
* **What it does:**
  * Synchronizes the semantic version across all four project manifests in one pass:
    - Root `package.json`
    - Rust crate `pcbfapi/Cargo.toml` (`[package]` section)
    - Extension manifest `extension/package.json`
    - Frontend manifest `extension/web-ui/package.json`
* **When to use:** Before making a new release or when bumping version numbers.

### 4. `scripts/generate-docs.js` — Automated Markdown Documentation Generator
* **Command:** `pnpm docs` or `node scripts/generate-docs.js`
* **What it does:**
  1. Scans all Rust source files in `pcbfapi/src/` (`main.rs`, `forge.rs`, `definitions.rs`, `tray.rs`), extracting module-level documentation (`//!`) and item doc comments (`///`).
  2. Scans TypeScript and JavaScript scripts for JSDoc comment blocks (`/** ... */`).
  3. Writes comprehensive Markdown documentation files into the `docs/` folder:
     - `docs/pcbfapi.md`: Rust API handlers, endpoints, structs, and compiler world methods.
     - `docs/scripts.md`: Script functions and packaging documentation.
     - `docs/README.md`: Technical documentation index.
* **When to use:** Whenever you add or modify Rust functions, API endpoints, or scripts, or automatically as part of the release workflow.

### 5. `release.sh` — Unified End-to-End Release Pipeline
* **Command:** `./release.sh [new-version]` (e.g. `./release.sh 0.4.0` or `./release.sh`)
* **What it does:**
  1. Updates the version across all manifests if a version parameter is passed.
  2. Runs `node scripts/generate-docs.js` to update documentation in `docs/`.
  3. Builds frontend webview and compiles extension TypeScript (`pnpm run build`).
  4. Packages the `.vsix` extension bundle.
  5. Publishes the extension to the VS Code Marketplace if `VSCE_PAT` is defined.
  6. Commits modified files and pushes to `origin main`.
  7. Cleans up any existing GitHub release/tag for this version (using `gh release delete`).
  8. Creates and pushes a fresh Git tag (`vX.Y.Z`), triggering the GitHub Actions `cargo-dist` workflow to build cross-platform binaries, installers, and update the Homebrew tap.
* **When to use:** When you are ready to publish a new official release of PCB Forge.

### 6. `retag.sh` — CI Re-trigger & VSIX Publish Utility
* **Command:** `./retag.sh`
* **What it does:**
  * Reads the current version from `pcbfapi/Cargo.toml`.
  * Builds and packages the `.vsix` bundle and publishes it to the VS Code Marketplace via `@vscode/vsce`.
  * Deletes any existing GitHub Release and local/remote Git tag for that version, then recreates and pushes the tag to re-trigger CI.
* **When to use:** When you need to publish an updated VSIX and re-trigger CI builds for the current version without bumping the version number.

### 7. `wipe-tag.sh` — Tag Teardown Utility
* **Command:** `./wipe-tag.sh`
* **What it does:**
  * Extracts the current version from `pcbfapi/Cargo.toml` and permanently deletes the tag locally and on GitHub remote without recreating it.
* **When to use:** When canceling a release or removing an accidental tag.

### 8. `install-api.sh` — Local CLI Daemon Installation
* **Command:** `./install-api.sh`
* **What it does:**
  * Runs `cargo build --release` inside `pcbfapi/` and copies the compiled binary to `~/.pcb-forge/bin/pcbfapi`.
* **When to use:** When developing or testing the Rust daemon natively on your system.

### 9. `scripts/generate_icons.py` — Icon Generator
* **Command:** `python3 scripts/generate_icons.py`
* **What it does:**
  * Uses Pillow / Python to generate multi-resolution PNG and icon assets from the master icon files for the system tray and extension.

---

## Quick Start for Development

### Prerequisites
- **Node.js** (v18+) & **pnpm**
- **Rust** & **Cargo** (latest stable)
- **KiCad 7+ or 8+** (with `kicad-cli` on PATH)
- **GitHub CLI (`gh`)** (optional, for release management)

### Local Build & Test Loop

1. **Install Dependencies:**
   ```bash
   pnpm install
   ```

2. **Check & Build Rust API Backend:**
   ```bash
   cargo check --manifest-path pcbfapi/Cargo.toml
   cargo build --manifest-path pcbfapi/Cargo.toml
   ```

3. **Develop the VS Code Extension & Webview:**
   ```bash
   # Build frontend and install extension into VS Code:
   pnpm deploy
   ```

4. **Generate Documentation:**
   ```bash
   pnpm docs
   ```

---

## Example & Testing Environment

A complete, self-contained example workspace is available in the [`test/`](./test) directory (see [`test/README.md`](./test/README.md) for full setup and usage instructions). It includes a sample `.pcbf` project configuration, cloned **Venturi** KiCad schematic and PCB files, and an automated script that installs the required template into `~/.pcb-forge/templates`, syncs its schema, and compiles a full multi-page PDF document via the `pcbfapi` daemon.

**Prerequisites:** `pcbfapi` installed via Homebrew or [GitHub Releases](https://github.com/David207025/PCB-Forge/releases), and the **PCB Forge** VS Code extension installed (from the Marketplace, a `.vsix` release, or locally via `pnpm deploy`).

**Typical workflow:**
1. Confirm the daemon is running (`PCB Forge: Start Background Service`) and KiCad is accessible (`PCB Forge: Check KiCad Access & Permissions`).
2. Create a template (`PCB Forge: Create Template`) or place one in `~/.pcb-forge/templates/src/`, then run `PCB Forge: Generate Templates`.
3. Create a project (`PCB Forge: Create Project`) and fill in fields/pages in the generated `.pcbf` file.
4. Run `PCB Forge: Generate Project` to compile the PDF.

**Other options:** The [`/media`](./media/) folder contains [CAPTIONS.md](./media/CAPTIONS.md) with videos and screenshots of PCB-Forge. One such recording shows the premade PCBF file ([`test.pcbf`](./test/test.pcbf)), as well as the process of generating the documentation.

### Useful commands

| Command (Command Palette) | Command ID | Backend / Action | Description |
| --- | --- | --- | --- |
| `PCB Forge: Open Dashboard` | `pcb-forge.openDashboard` | Opens webview panel | Opens the PCB Forge dashboard UI in an editor tab. |
| `PCB Forge: Create Template` | `pcb-forge.createTemplate` | `POST /init-template` | Prompts for a template name and initializes a new template in `~/.pcb-forge/templates/src/`. |
| `PCB Forge: Create Project` | `pcb-forge.createProject` | `POST /init-project` | Prompts for a template name and target directory, then creates a `<template>.pcbf` project file. |
| `PCB Forge: Generate Templates` | `pcb-forge.generateTemplates` | `POST /gen-templates` | Regenerates JSON schemas for all templates in `~/.pcb-forge/templates/generated/` and refreshes the dashboard. |
| `PCB Forge: Generate Project` | `pcb-forge.generateProject` | `POST /gen-project` | Validates and compiles a `.pcbf` project file into a PDF. Uses the active editor, `.env` `PROJECT_PATH`, or a file picker. |
| `PCB Forge: Export pages to Typst` | `pcb-forge.exportPages` | `POST /export-pages` | Exports the active `.pcbf` project's pages to Typst source files in a chosen folder (or the default location). |
| `PCB Forge: Check KiCad Access & Permissions` | `pcb-forge.checkAccess` | `POST /check-access` (fallback: `pcbfapi check-access`) | Verifies KiCad CLI availability and prompts for OS permissions if needed. |
| `PCB Forge: Register Background Service (Boot Autostart)` | `pcb-forge.installDaemon` | `pcbfapi service install` | Registers `pcbfapi` as an auto-starting background service (LaunchAgent / systemd / Windows service). |
| `PCB Forge: Start Background Service` | `pcb-forge.startDaemon` | `pcbfapi service start` (fallback: `brew services start` / `systemctl --user start`) | Starts the `pcbfapi` daemon and polls `/health` until it comes online. |
| `PCB Forge: Stop Background Service` | `pcb-forge.stopDaemon` | `pcbfapi service stop` (fallback: `brew services stop`) | Stops the running `pcbfapi` background service and updates the status bar. |
| `PCB Forge: Restart Background Service` | `pcb-forge.restartDaemon` | Stop then start service | Stops the daemon, waits 1 second, and starts it again. |

