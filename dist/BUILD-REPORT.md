# BUILD REPORT

## Build environment
- Host: Linux x64
- Rust: 1.100.1
- Target: x86_64-pc-windows-msvc
- Toolchain: cargo-xwin

## Results
- `cargo test --workspace --exclude ivm-desktop`: passed (core 8, packages 6, platform 4, runtime 7, storage 4, device-manager 0 tests).
- `cargo xwin build --release --target x86_64-pc-windows-msvc -p ivm-cli`: success.
- `cargo xwin build --release --target x86_64-pc-windows-msvc -p ivm-desktop`: success.
- NSIS installer: success.
- Portable ZIP: success.

## Not tested
- Windows runtime execution of iVM.exe (Linux host).
- macOS companion build and tests.
- MSI package (no WiX toolchain in this environment).
- WebView2 presence on target Windows machine.
