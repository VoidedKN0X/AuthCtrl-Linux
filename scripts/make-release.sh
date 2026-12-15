#!/bin/sh
# Builds the phone release tarball: AuthCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (authctrl, icon, desktop entry, LICENSE, install.sh). Never with the test hooks.
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release --bin authctrl
R=target/release-pkg/AuthCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/authctrl "$R/"
cp data/com.vknxworks.AuthCtrl.desktop data/com.vknxworks.AuthCtrl.metainfo.xml data/icons/com.vknxworks.AuthCtrl.png LICENSE "$R/"
cp scripts/install.sh "$R/install.sh"
chmod +x "$R/install.sh" "$R/authctrl"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
