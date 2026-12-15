#!/bin/sh
# Installs AuthCtrl for you in ~/.local (no root). Run it in this folder:
#
#   sh install.sh             install or update
#   sh install.sh --remove    remove the app (your vault stays in ~/.local/share/authctrl)
#
# Needs: gtk4.0 libadwaita gnome-keyring libcamera libcamera-ipa (fprintd for fingerprint unlock)
set -eu
cd "$(dirname "$0")"
A=~/.local/share/applications/com.vknxworks.AuthCtrl.desktop
case "${1:-}" in
--remove)
    rm -f ~/.local/bin/authctrl "$A" ~/.local/share/icons/hicolor/256x256/apps/com.vknxworks.AuthCtrl.png
    update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
    echo "AuthCtrl removed. Your vault stays in ~/.local/share/authctrl until you delete it."
    exit 0 ;;
esac
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 authctrl ~/.local/bin/authctrl.new && mv -f ~/.local/bin/authctrl.new ~/.local/bin/authctrl
sed "s#^Exec=authctrl#Exec=$HOME/.local/bin/authctrl#" com.vknxworks.AuthCtrl.desktop > "$A"
install -m 644 com.vknxworks.AuthCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
pkill -x authctrl 2>/dev/null || true
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
echo "AuthCtrl installed. Open it from the app grid."
