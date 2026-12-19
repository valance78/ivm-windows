# Architecture

iVM is a Rust workspace with a Tauri 2 desktop frontend.

## Crates
- `ivm-core`: typed errors, capabilities, device model, OS catalog, runtime trait.
- `ivm-storage`: SQLite storage and migrations.
- `ivm-packages`: IPA/.app/.zip inspection and Mach-O parsing.
- `ivm-platform-windows`: host diagnostics, metrics, secret storage, shortcuts.
- `ivm-runtime`: remote Xcode, physical device, legacy HLE, local compatibility backends.
- `ivm-device-manager`: device lifecycle, package installation, snapshots, connections, diagnostics.
- `ivm-cli`: command line interface.
- `ivm-desktop`: Tauri desktop application.

## Runtime model
`RuntimeBackend` exposes capabilities. Unsupported operations return `UnsupportedCapability`. Modern iOS runs through Remote Xcode Simulator. Legacy HLE runs as an external process. Unavailable runtimes are reported honestly.

## Data
SQLite stores devices, installed apps, snapshots, and connections. Snapshots are data copies, not full VM snapshots.
