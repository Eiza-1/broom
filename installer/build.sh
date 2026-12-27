#!/usr/bin/env bash
# Builds dist/Broom.exe and dist/Broom-<version>-setup.exe. Needs Rust and NSIS (set MAKENSIS if it isn't on PATH).
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release --locked
mkdir -p dist
cp target/release/broom.exe dist/Broom.exe
"${MAKENSIS:-makensis}" -V2 -DVERSION="$version" installer/broom.nsi
ls -l dist
