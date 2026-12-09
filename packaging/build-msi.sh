#!/bin/sh
# Builds the Windows installer (MSI) of a Windows build on Linux: 64-bit by default, 32-bit with the argument "32".
# Run packaging/build-windows.sh (with the same argument) first: the MSI takes rustora.exe and the licence files from
# target/windows (or target/windows32). The installer is described by packaging/rustora.wxs.
# Needs: apt install wixl (msitools)
# Output: target/windows/rustora.msi (or target/windows32/rustora.msi)
set -eu
cd "$(dirname "$0")/.."
command -v wixl >/dev/null || { echo "wixl is missing: apt install wixl" >&2; exit 1; }
# The GUIDs never change: the upgrade code ties the versions together (a newer one replaces an older one), and the
# components' are how Windows knows the installed files. The 64- and 32-bit installers are separate products.
case "${1:-64}" in
  64) DIR=target/windows; ARCH=x64; PF=ProgramFiles64Folder; WIN64=yes; MENU_NAME=RustOra
      UPGRADE=854e99c8-f811-4c5f-88cb-de88c97e2e9a; MAIN=a8cb3378-0178-496d-b10d-068f7bd5115f
      MENU=f6043fdf-00b8-4457-b476-d8402e9b0eee ;;
  32) DIR=target/windows32; ARCH=x86; PF=ProgramFilesFolder; WIN64=no; MENU_NAME="RustOra (32-bit)"
      UPGRADE=20881b47-eb99-4052-bced-d268d3bfbfa4; MAIN=e69b559f-f654-4fac-988c-13ddaab144f0
      MENU=718b36bb-7840-4260-8cd6-8a199459ab30 ;;
  *) echo "usage: $0 [64|32]" >&2; exit 2 ;;
esac
[ -f "$DIR/rustora.exe" ] || { echo "no $DIR/rustora.exe: run packaging/build-windows.sh ${1:-64} first" >&2; exit 1; }
VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)
wixl -a "$ARCH" -o "$DIR/rustora.msi" \
  -D Version="$VERSION" -D Dir="$DIR" -D ProgramFiles="$PF" -D Win64="$WIN64" -D MenuName="$MENU_NAME" \
  -D UpgradeCode="$UPGRADE" -D MainGuid="$MAIN" -D MenuGuid="$MENU" \
  packaging/rustora.wxs
echo "Built $DIR/rustora.msi"
