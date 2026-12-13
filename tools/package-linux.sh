#!/usr/bin/env bash
# Package the XWayland keyboard bridge without changing the build output.
set -euo pipefail
executable=${1:?expected a path to the release executable}
archive=${2:?expected an output archive path}
root=$(cd "$(dirname "$0")/.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

install -m 755 "$executable" "$stage/tockpaste"
install -m 644 "$root/LICENSE" "$stage/LICENSE"
mkdir "$stage/tockpaste-libs"
# libxkbcommon-x11 shares private state with libxkbcommon. Ship the pair
# from the same build to avoid mixing incompatible keyboard state layouts.
for pair in libxkbcommon0:libxkbcommon.so.0 libxkbcommon-x11-0:libxkbcommon-x11.so.0 libxcb-xkb1:libxcb-xkb.so.1; do
    package=${pair%:*}
    soname=${pair#*:}
    install -m 644 "/usr/lib/x86_64-linux-gnu/$soname" "$stage/tockpaste-libs/$soname"
    install -m 644 "/usr/share/doc/$package/copyright" "$stage/tockpaste-libs/$package.LICENSE"
done
# RUNPATH applies only to direct dependencies. The bridge also needs its sibling.
patchelf --set-rpath '$ORIGIN/tockpaste-libs' "$stage/tockpaste"
patchelf --set-rpath '$ORIGIN' "$stage/tockpaste-libs/libxkbcommon-x11.so.0"
tar -czf "$archive" -C "$stage" tockpaste LICENSE tockpaste-libs
