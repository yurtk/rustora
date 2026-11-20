#!/bin/sh
# Prints short release notes (Markdown) for a version: the commit subjects since the previous release tag, the
# download files and their requirements, and a link to the full changelog. release.sh uses it for the draft release.
#
# Usage: ./packaging/release-notes.sh [VERSION] [UNTIL]
#   VERSION  the version being released (default: the one in Cargo.toml)
#   UNTIL    the last commit to include (default: HEAD; use the tag, e.g. v0.1.1, for a release made already)
# Commits that only change the version ("Version 0.1.1", "Release 0.2.0", "Bump version…") are left out.
set -eu
cd "$(dirname "$0")/.."

VERSION="${1:-$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)}"
UNTIL="${2:-HEAD}"
TAG="v$VERSION"
REPO="https://github.com/yurtk/rustora"
# the release before this one: the newest tag reachable from UNTIL, other than this version's own
PREV=$(git describe --tags --abbrev=0 --exclude "$TAG" "$UNTIL" 2>/dev/null || true)
RANGE="${PREV:+$PREV..}$UNTIL"

CHANGES=$(git log --reverse --no-merges --format='- %s' "$RANGE" \
  | grep -v -i -E '^- (version|release|bump( the)? version)( to)? v?[0-9]+(\.[0-9]+)*' || true)

echo "## What's changed"
echo
if [ -n "$CHANGES" ]; then echo "$CHANGES"; else echo "- Maintenance release."; fi
cat <<EOF

## Downloads

| File | Platform | Needs |
|---|---|---|
| \`rustora-$VERSION-linux-x86_64.AppImage\` | Linux x86-64 | \`libaio\` (Oracle Instant Client is included) |
| \`rustora-$VERSION-windows-x64.zip\` | Windows 10 / 11, 64-bit | 64-bit Oracle Instant Client on \`PATH\` or next to the .exe |
| \`rustora-$VERSION-windows-x86.zip\` | Windows 10, 32-bit | 32-bit Oracle Instant Client (19c) |

Check the files with \`sha256sum -c SHA256SUMS.txt\`. See the [user guide]($REPO/blob/$TAG/docs/GUIDE.md) for details.

The AppImage includes Oracle Instant Client, redistributed unmodified under Oracle's own licence (not RustOra's).
EOF
if [ -n "$PREV" ]; then
  printf '\n**Full changelog**: %s/compare/%s...%s\n' "$REPO" "$PREV" "$TAG"
fi
