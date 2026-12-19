// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "iVMCompanion",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "ivm-companion", targets: ["iVMCompanion"])],
    targets: [.executableTarget(name: "iVMCompanion", path: "Sources")]
)
