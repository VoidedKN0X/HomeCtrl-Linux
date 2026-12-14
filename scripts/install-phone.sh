#!/bin/sh
# Build HomeCtrl for the phone here, then install it into the phone user's ~/.local
# (no root needed): binary, app-grid entry and icon. A running HomeCtrl keeps running (it picks up
# the new binary when it's started again).
#   PHONE=user@172.16.42.1 scripts/install-phone.sh
set -eu
cd "$(dirname "$0")/.."
PHONE="${PHONE:-user@172.16.42.1}"
SSH_OPTS="${SSH_OPTS:-}"
PROFILE="${PROFILE:-release}"
sh scripts/build-phone.sh --profile "$PROFILE"
tar -cf - -C target/aarch64-unknown-linux-musl/"$PROFILE" homectrl -C "$PWD/data" com.vknxworks.HomeCtrl.desktop -C "$PWD/data/icons" com.vknxworks.HomeCtrl.png |
ssh $SSH_OPTS "$PHONE" 'set -e
  d=$(mktemp -d); tar -xf - -C "$d"
  mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
  install -m 755 "$d/homectrl" ~/.local/bin/homectrl.new && mv -f ~/.local/bin/homectrl.new ~/.local/bin/homectrl
  sed "s#^Exec=homectrl#Exec=$HOME/.local/bin/homectrl#" "$d/com.vknxworks.HomeCtrl.desktop" > ~/.local/share/applications/com.vknxworks.HomeCtrl.desktop
  install -m 644 "$d/com.vknxworks.HomeCtrl.png" ~/.local/share/icons/hicolor/256x256/apps/
  rm -rf "$d"
  gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
  update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
  echo "installed: ~/.local/bin/homectrl"'
