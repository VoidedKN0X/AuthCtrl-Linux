#!/bin/sh
# Build AuthCtrl's release here, then install it into the phone user's ~/.local with the release's
# install.sh (no root).
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
T=$(sh scripts/make-release.sh | tail -1)
cat "$T" | ssh $SSH_OPTS "$PHONE" 'set -e; d=$(mktemp -d); tar -xzf - -C "$d"; sh "$d"/AuthCtrl-Linux-*/install.sh; rm -rf "$d"'
