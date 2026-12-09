#!/bin/sh
# Builds every release file in one go: tests, the Linux AppImage, the 64- and 32-bit Windows .exe (zipped with
# the licence files, and as an MSI installer) and SHA256SUMS.txt, into target/release-files/<version>/. The version is the one in Cargo.toml
# ([workspace.package] version).
#
# Usage: INSTANTCLIENT_DIR=/opt/oracle/instantclient_21_9 ./packaging/release.sh [--publish] [--notes FILE]
#   --publish     also tags v<version>, pushes main and the tag, and creates a *draft* GitHub release with the
#                 files (needs gh, logged in); review it on GitHub and press "Publish release"
#   --notes FILE  release notes for the draft (Markdown); without it they are written by release-notes.sh from
#                 the commit messages since the previous release (see target/release-files/<version>-notes.md)
#   --no-32       skip the 32-bit Windows build
# Needs what the build scripts need: see build-appimage.sh, build-windows.sh and build-msi.sh.
set -eu
cd "$(dirname "$0")/.."

PUBLISH=0 NOTES="" WIN32=1
while [ $# -gt 0 ]; do
  case "$1" in
    --publish) PUBLISH=1 ;;
    --notes) NOTES="$2"; shift ;;
    --no-32) WIN32=0 ;;
    *) echo "usage: $0 [--publish] [--notes FILE] [--no-32]" >&2; exit 2 ;;
  esac
  shift
done
: "${INSTANTCLIENT_DIR:?set INSTANTCLIENT_DIR to the unzipped Oracle Instant Client (Linux x86-64) directory}"
[ -z "$NOTES" ] || [ -f "$NOTES" ] || { echo "no such notes file: $NOTES" >&2; exit 2; }

VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)
[ -n "$VERSION" ] || { echo "no version in [workspace.package] of Cargo.toml" >&2; exit 1; }
TAG="v$VERSION"
OUT="target/release-files/$VERSION"
step() { printf '\n=== %s\n' "$*"; }

if [ "$PUBLISH" = 1 ]; then
  # checked before the long build, so a mistake shows at once
  command -v gh >/dev/null || { echo "--publish needs the GitHub CLI (gh)" >&2; exit 1; }
  [ -z "$(git status --porcelain)" ] || { echo "commit your changes first (git status is not clean)" >&2; exit 1; }
  [ "$(git branch --show-current)" = main ] || { echo "switch to the main branch first" >&2; exit 1; }
  if git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
    echo "tag $TAG exists already: raise the version in Cargo.toml" >&2; exit 1
  fi
fi

command -v wixl >/dev/null || { echo "the MSI installers need wixl: apt install wixl" >&2; exit 1; }

step "RustOra $VERSION: tests"
cargo test --workspace --quiet

rm -rf "$OUT"; mkdir -p "$OUT"

step "Linux AppImage"
./packaging/build-appimage.sh
mv RustOra-x86_64.AppImage "$OUT/rustora-$VERSION-linux-x86_64.AppImage"

# one Windows build: the .exe and the licence files zipped, and the MSI installer of them
windows() {  # 64 or 32, build dir, file name without the extension
  ./packaging/build-windows.sh "$1"
  zip="$(pwd)/$OUT/$3.zip"
  ( cd "$2" && zip -q -9 "$zip" rustora.exe LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.txt )
  ./packaging/build-msi.sh "$1"
  cp "$2/rustora.msi" "$OUT/$3.msi"
}
step "Windows 64-bit"
windows 64 target/windows "rustora-$VERSION-windows-x64"
if [ "$WIN32" = 1 ]; then
  step "Windows 32-bit"
  windows 32 target/windows32 "rustora-$VERSION-windows-x86"
fi

( cd "$OUT" && sha256sum -- * > SHA256SUMS.txt )
# release notes from the commits, unless given; kept next to the files (not among them: those are uploaded)
if [ -z "$NOTES" ]; then
  NOTES="target/release-files/$VERSION-notes.md"
  ./packaging/release-notes.sh "$VERSION" > "$NOTES"
fi
step "Release files in $OUT"
ls -lh "$OUT"
echo "Release notes: $NOTES"

if [ "$PUBLISH" = 1 ]; then
  # the build regenerates THIRD-PARTY-LICENSES.txt: it must not have changed since the last commit
  [ -z "$(git status --porcelain)" ] || { echo "the build changed tracked files (see git status): commit them and run again" >&2; exit 1; }
  step "Tag $TAG, push, draft release"
  git tag -a "$TAG" -m "RustOra $VERSION"
  git push origin main "$TAG"
  gh release create "$TAG" "$OUT"/* --draft --title "RustOra $VERSION" --notes-file "$NOTES"
  echo "Draft created: review it on GitHub and press \"Publish release\"."
fi
