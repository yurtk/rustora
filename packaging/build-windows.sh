#!/bin/sh
# Cross-compiles the desktop app to a Windows .exe on Linux: 64-bit by default, 32-bit with the argument "32".
# Needs, for 64-bit: rustup target add x86_64-pc-windows-gnu; apt install gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64
#       for 32-bit: rustup target add i686-pc-windows-gnu; apt install gcc-mingw-w64-i686 binutils-mingw-w64-i686
# Output: target/windows/rustora.exe (or target/windows32/rustora.exe). To run it, Windows needs Oracle Instant
# Client of the same bitness (64- or 32-bit) on PATH or its DLLs next to the .exe (plus the Visual C++ runtime
# Instant Client requires). The licence files and the third-party notices (packaging/third-party.py, needs python3)
# go next to the .exe.
set -eu
cd "$(dirname "$0")/.."
case "${1:-64}" in
  64) TARGET=x86_64-pc-windows-gnu; OUT=target/windows ;;
  32) TARGET=i686-pc-windows-gnu; OUT=target/windows32 ;;
  *) echo "usage: $0 [64|32]" >&2; exit 2 ;;
esac
cargo build --release -p ui --target "$TARGET"
mkdir -p "$OUT"
cp "target/$TARGET/release/ui.exe" "$OUT/rustora.exe"
python3 packaging/third-party.py
cp LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.txt "$OUT/"
echo "Built $OUT/rustora.exe"
