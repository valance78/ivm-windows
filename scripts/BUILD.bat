@echo off
setlocal
cargo build --release -p ivm-cli || exit /b 1
cd apps\desktop
npm install
npm run build
cd ..\..
cargo build --release -p ivm-desktop || exit /b 1
endlocal
