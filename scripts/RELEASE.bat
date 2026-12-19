@echo off
setlocal
cargo test --workspace --exclude ivm-desktop || exit /b 1
scripts\BUILD.bat || exit /b 1
makensis installer\iVM.nsi || exit /b 1
echo Release complete.
endlocal
