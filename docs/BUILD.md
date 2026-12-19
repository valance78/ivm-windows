# Build

## Rust crates
```
cargo test --workspace --exclude ivm-desktop
cargo build --release -p ivm-cli
```

## Desktop
```
cd apps/desktop
npm install
npm run build
cd ../..
cargo xwin build --release --target x86_64-pc-windows-msvc -p ivm-desktop
```

## Installer
```
makensis installer/iVM.nsi
```
