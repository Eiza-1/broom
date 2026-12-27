#!/usr/bin/env bash
# Runs a real clean, so it only runs on a throwaway CI machine.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = "true" ] || { echo "Refusing to run outside CI: this deletes files."; exit 1; }
cd "$(dirname "$0")/.."
bin=target/release/broom
[ -f "$bin" ] || bin=target/aarch64-apple-darwin/release/broom
app=app; [ "$RUNNER_OS" = Windows ] && app=app.exe
base="$HOME/broom-check"

project() {
  mkdir -p "$base/$1/src" "$base/$1/target/release/deps" "$base/$1/target/debug/deps"
  echo '[package]' > "$base/$1/Cargo.toml"
  echo 'fn main() {}' > "$base/$1/src/main.rs"
  echo '{}' > "$base/$1/target/.rustc_info.json"
  echo tag > "$base/$1/target/CACHEDIR.TAG"
  echo program > "$base/$1/target/release/$app"
  head -c 3000000 /dev/zero > "$base/$1/target/debug/deps/big.rlib"
}
project stale
project recent
find "$base/stale" -depth -exec touch -t 202401010000 {} +
mkdir -p "$HOME/Documents" "$HOME/Downloads" "$base/mine/target" "$HOME/.cargo/bin"
echo keep > "$HOME/Documents/report.txt"
echo keep > "$HOME/Downloads/old.txt"
echo keep > "$base/mine/target/thesis.txt"
echo keep > "$HOME/.cargo/bin/broom-check-tool"
touch -t 202001010000 "$HOME/Documents/report.txt" "$HOME/Downloads/old.txt" "$base/mine/target/thesis.txt" "$HOME/.cargo/bin/broom-check-tool"
tools_before=$(ls "$HOME/.cargo/bin")

"$bin" --auto

gone() { [ ! -e "$1" ] || { echo "FAILED: should be gone: $1"; exit 1; }; }
kept() { [ -e "$1" ] || { echo "FAILED: should still be here: $1"; exit 1; }; }
gone "$base/stale/target"
kept "$base/stale/src/main.rs"
kept "$base/recent/target/debug/deps/big.rlib"
kept "$HOME/Documents/report.txt"
kept "$HOME/Downloads/old.txt"
kept "$base/mine/target/thesis.txt"
[ "$tools_before" = "$(ls "$HOME/.cargo/bin")" ] || { echo "FAILED: .cargo/bin changed"; exit 1; }
[ -n "$(find "$HOME/Documents/Broom saved installers" -name "$app")" ] || { echo "FAILED: release program wasn't saved"; exit 1; }
rustc --version
echo "Real clean passed."
