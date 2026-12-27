#!/usr/bin/env bash
# Builds dist/Broom-<version>-linux-x64.tar.gz
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name="Broom-$version-linux-x64"
cargo build --release --locked
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp target/release/broom LICENSE assets/fonts/*-OFL.txt "dist/$name/"
cp assets/icon.png "dist/$name/broom.png"
cat > "dist/$name/install.sh" <<'EOF'
#!/bin/sh
# Installs Broom for your account only. Run with --remove to uninstall.
set -e
bin="$HOME/.local/bin/broom"
icon="$HOME/.local/share/icons/broom.png"
menu="$HOME/.local/share/applications/broom.desktop"
if [ "$1" = "--remove" ]; then
  rm -f "$bin" "$icon" "$menu"
  echo "Broom removed."
  exit 0
fi
cd "$(dirname "$0")"
mkdir -p "$(dirname "$bin")" "$(dirname "$icon")" "$(dirname "$menu")"
install -m 755 broom "$bin"
install -m 644 broom.png "$icon"
printf '[Desktop Entry]\nType=Application\nName=Broom\nComment=Free up disk space\nExec="%s"\nIcon=%s\nCategories=Utility;System;\n' "$bin" "$icon" > "$menu"
echo "Broom is in your app menu."
EOF
chmod +x "dist/$name/install.sh"
tar -czf "dist/$name.tar.gz" -C dist "$name"
rm -rf "dist/$name"
