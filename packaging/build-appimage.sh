#!/bin/sh
# Usage: INSTANTCLIENT_DIR=/path/to/instantclient_23_x ./packaging/build-appimage.sh
# Get "Basic" or "Basic Light" (Linux x86-64 zip) from Oracle and unzip it; it is bundled into the AppImage, with
# its licence files (under Oracle's licence: read it before publishing the AppImage). RustOra's licence files and
# the third-party notices (packaging/third-party.py, needs python3) go to usr/share/doc/rustora.
set -eu
: "${INSTANTCLIENT_DIR:?set INSTANTCLIENT_DIR to the unzipped Oracle Instant Client directory}"
cd "$(dirname "$0")/.."
ARCH="${ARCH:-x86_64}"
# the program runs where glibc is at least as new as the one it asks for, which is the building system's for some
# functions: see old-glibc.c
link=""
if [ "$ARCH" = x86_64 ]; then
  mkdir -p target
  cc -O2 -fPIC -c packaging/old-glibc.c -o target/old-glibc.o
  link="-C link-arg=$PWD/target/old-glibc.o -C link-arg=-lm"
  for f in acosf acoshf asinf atan2f coshf sinhf; do link="$link -C link-arg=-Wl,--wrap=$f"; done
fi
# shellcheck disable=SC2086  # $link is a list of arguments
cargo rustc --release -p ui -- $link
# no newer than the releases have needed so far; a library update or a new system can bring in another such function
NEEDS=$(objdump -T target/release/ui | sed -n 's/.*GLIBC_\([0-9.]*\).*/\1/p' | sort -Vu | tail -1)
[ "$(printf '%s\n2.39\n' "$NEEDS" | sort -V | tail -1)" = 2.39 ] || {
  echo "the program needs glibc $NEEDS, newer than 2.39: see 'objdump -T target/release/ui' and packaging/old-glibc.c" >&2
  exit 1; }
A=target/appdir; rm -rf "$A"; mkdir -p "$A/usr/bin" "$A/usr/lib/instantclient"
cp target/release/ui "$A/usr/bin/rustora"
cp -a "$INSTANTCLIENT_DIR"/. "$A/usr/lib/instantclient/"
python3 packaging/third-party.py
mkdir -p "$A/usr/share/doc/rustora"
cp LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.txt "$A/usr/share/doc/rustora/"
( cd "$A/usr/lib/instantclient"
  [ -e libclntsh.so ] || ln -s "$(ls libclntsh.so.* | head -1)" libclntsh.so )
# Instant Client looks for libaio.so.1, but Debian 13, Ubuntu 24.04 and newer have the same library as
# libaio.so.1t64. The link gives it the old name; elsewhere it points to nothing, and the loader goes on to the
# system's own libaio.so.1
mkdir -p "$A/usr/lib/libaio"
ln -s "/usr/lib/$ARCH-linux-gnu/libaio.so.1t64" "$A/usr/lib/libaio/libaio.so.1"

cat > "$A/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$HERE/usr/lib/instantclient:$HERE/usr/lib/libaio${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/usr/bin/rustora" "$@"
RUN
chmod +x "$A/AppRun"

cat > "$A/rustora.desktop" <<'DESK'
[Desktop Entry]
Type=Application
Name=RustOra
Comment=Oracle database developer tool
Exec=rustora
Icon=rustora
Categories=Development;Database;
DESK

# app icon (regenerate with packaging/make-icon.py)
cp packaging/icon.png "$A/rustora.png"
ln -s rustora.png "$A/.DirIcon"
mkdir -p "$A/usr/share/icons/hicolor/256x256/apps"
cp packaging/icon.png "$A/usr/share/icons/hicolor/256x256/apps/rustora.png"

[ -x target/appimagetool ] || {
  curl -L -o target/appimagetool "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
  chmod +x target/appimagetool; }
ARCH=$ARCH target/appimagetool --appimage-extract-and-run "$A" "RustOra-$ARCH.AppImage"
echo "Built RustOra-$ARCH.AppImage"
