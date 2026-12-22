#!/bin/sh
# Builds the phone release tarball: HomeCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (homectrl, icon, desktop entry, licence, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/HomeCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/homectrl "$R/"
cp data/com.vknxworks.HomeCtrl.desktop data/com.vknxworks.HomeCtrl.metainfo.xml data/icons/com.vknxworks.HomeCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs HomeCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs: gtk4.0 libadwaita gnome-keyring (and upower for the battery sensors, fprintd for fingerprint unlock)
#   sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 homectrl ~/.local/bin/homectrl.new && mv -f ~/.local/bin/homectrl.new ~/.local/bin/homectrl
sed "s#^Exec=homectrl#Exec=$HOME/.local/bin/homectrl#" com.vknxworks.HomeCtrl.desktop > ~/.local/share/applications/com.vknxworks.HomeCtrl.desktop
install -m 644 com.vknxworks.HomeCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
echo "HomeCtrl installed. Open it from the app grid."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
