# Feasibility

## Host environment
- Development host: Linux x64.
- Rust 1.100.1, cargo-xwin, Node.js 24, pnpm 12.
- Windows target: x86_64-pc-windows-msvc.
- macOS companion cannot be built or tested on this host.

## Runtime feasibility
- Remote Xcode Simulator is the only supported modern iOS runtime. It requires a Mac with Xcode 27.3 and macOS Tahoe 26.6+.
- touchHLE is supported only for 32-bit iPhone OS 2.x-4.0.x applications, launched as a separate user process. It is not bundled.
- Physical Device and Local Compatibility are reported as unavailable; no fake engine is implemented.
- iOS 27.3 (24C69), Xcode 27.3 (27C47), Simulator runtimes iOS 17+ are referenced from the OS catalog.

## Conclusion
A native Windows executable and installer can be produced. Modern iOS execution requires a paired Mac. Windows-only local modern iOS emulation is not implemented.
