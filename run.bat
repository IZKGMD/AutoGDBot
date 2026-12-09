@echo off
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust Cargo not found. Install Rust from https://rustup.rs/ and reopen this window.
  pause
  exit /b 1
)
cargo run --release
if errorlevel 1 pause
