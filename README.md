# HyperTransfer

Cross-platform desktop file-transfer software. The goal is to minimize verified end-to-end completion time for arbitrary file sizes on both local and internet connections.

**Stage: Module 01 — project foundation.** The approved frontend is preserved exactly. Its file transfers, connection pairing and speed readings are simulations. The Rust engine, real network discovery, encryption and resumable file transmission will be implemented in later modules.

## Getting started (Windows)

1. Install [Node.js](https://nodejs.org/) (20 or newer), [Git](https://git-scm.com/), and [Rust](https://rustup.rs/).
2. Install Microsoft C++ Build Tools with the **Desktop development with C++** workload, and Microsoft Edge WebView2 if needed. See the [official Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).
3. Open this folder in VS Code. From the terminal:

```powershell
node --version
npm --version
rustc --version
cargo --version
npm install
npm run dev
```

The first native build downloads Rust dependencies and can take several minutes. Generate the Node and Cargo lockfiles and commit them once dependency resolution is verified.

To preview the unchanged UI in a browser without installing dependencies:

```powershell
npm run preview
```

Open http://127.0.0.1:5173. Browser preview requires Node only; it performs no real transfer. For static checks:

```powershell
npm run check
```

When Rust and system dependencies are installed, run native checks:

```powershell
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml
npm run build
```

## Structure

- `frontend/`: unchanged approved UI (HTML, CSS and JavaScript).
- `src-tauri/`: native Tauri host, window configuration and Rust module boundaries.
- `scripts/`: browser-only local preview.
- `tests/`: dependency-free foundation tests.
- `docs/`: architecture, module roadmap and branch workflow.

## Performance contract

Online bandwidth assumption: 100–150 Mbps. Offline transfers must work without internet over a local network. File-size accounting uses 64-bit integers; no arbitrary application limit is planned, but actual storage, filesystem and connection limits apply. The 15-minute target is evaluated against complete receiver-side verified and saved file delivery, not enqueueing, link generation or merely copying metadata. At 100–150 Mbps, only 11.25–16.875 GB of new data can theoretically cross the connection in 15 minutes before overhead. Compression and reuse are workload-dependent; arbitrary incompressible data cannot be guaranteed to meet the target.

## Git development

See [module roadmap](docs/ROADMAP.md) and [Git workflow](docs/GIT_WORKFLOW.md). Each module has its own branch, and tested changes are merged into main before the next dependent module starts.
