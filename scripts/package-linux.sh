#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

NAME="stilus"
VERSION=$(sed -nE 's/^version = "(.*)"$/\1/p' Cargo.toml | head -n1)
DIST="dist"

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "error: this script must run on Linux" >&2
  exit 1
fi

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  cargo build --release --locked
fi

mkdir -p "$DIST"

# Portable tarball
PKG="$NAME-$VERSION-linux-x86_64"
rm -rf "$DIST/$PKG"
mkdir -p "$DIST/$PKG"
cp target/release/stilus "$DIST/$PKG/"
cp LICENSE README.md README.zh-CN.md "$DIST/$PKG/"
cp -R assets/licenses "$DIST/$PKG/licenses"
if [[ -f THIRD_PARTY_NOTICES.txt ]]; then
  cp THIRD_PARTY_NOTICES.txt "$DIST/$PKG/licenses/"
fi
tar -czf "$DIST/$PKG.tar.gz" -C "$DIST" "$PKG"

# Debian package
DEB_ROOT="$DIST/deb-root"
rm -rf "$DEB_ROOT"
install -Dm755 target/release/stilus "$DEB_ROOT/usr/bin/stilus"
install -Dm644 packaging/linux/stilus.desktop "$DEB_ROOT/usr/share/applications/stilus.desktop"
install -Dm644 assets/icons/stilus-256.png "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps/stilus.png"

DOCDIR="$DEB_ROOT/usr/share/doc/stilus"
install -d "$DOCDIR"
cp LICENSE README.md README.zh-CN.md "$DOCDIR/"
cp -R assets/licenses "$DOCDIR/licenses"
if [[ -f THIRD_PARTY_NOTICES.txt ]]; then
  cp THIRD_PARTY_NOTICES.txt "$DOCDIR/"
fi

mkdir -p "$DEB_ROOT/DEBIAN"
cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: $NAME
Version: $VERSION
Architecture: amd64
Maintainer: Xavi Lee <awxiaoxian2020@163.com>
Section: editors
Priority: optional
Homepage: https://github.com/awxiaoxian2020/stilus
Depends: libc6, libgtk-3-0, libxkbcommon0, libgl1, libx11-6, libxcb1
Recommends: fonts-noto-cjk
Description: A fast, native, cross-platform Markdown editor built in pure Rust
 Stilus is a lightweight native Markdown editor with WYSIWYG block
 editing, LaTeX math, draw.io diagrams, syntax highlighting and
 PDF/Word export.
EOF

dpkg-deb --build --root-owner-group "$DEB_ROOT" "$DIST/${NAME}_${VERSION}_amd64.deb" >/dev/null

echo "Created:"
echo "  $DIST/$PKG.tar.gz"
echo "  $DIST/${NAME}_${VERSION}_amd64.deb"