# Compatibility

## Supported runtimes
- Remote Xcode Simulator: modern iOS, requires Mac.
- Legacy HLE: iPhone OS 2.x-4.0.x 32-bit only.
- Physical Device: architecture only; execution depends on authorized device and signed apps.
- Local Compatibility: unavailable.

## IPA compatibility
- IPA files are inspected without execution.
- iPhoneSimulator builds and device builds are distinguished by Mach-O platform and architecture.
- Device-build IPAs cannot run in a simulator.
