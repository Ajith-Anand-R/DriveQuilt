#!/usr/bin/env bash
# Builds pinned upstream rclone (v1.75.2) from source for DriveQuilt.
# Usage: ./scripts/build_rclone.sh [out_dir]
set -euo pipefail

OUT_DIR="${1:-dist/rclone}"
TAG="${RCLONE_TAG:-v1.75.2}"
EXPECTED_COMMIT="${RCLONE_COMMIT:-be8d6044eacb843b74d335db0c5fbe09222031fe}"

command -v go >/dev/null 2>&1 || { echo "Go toolchain not found on PATH" >&2; exit 1; }

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

mkdir -p "$OUT_DIR"
git clone --depth 1 --branch "$TAG" https://github.com/rclone/rclone.git "$WORK_DIR/rclone"

cd "$WORK_DIR/rclone"
ACTUAL_COMMIT="$(git rev-parse HEAD)"
if [ -n "$EXPECTED_COMMIT" ] && [ "$ACTUAL_COMMIT" != "$EXPECTED_COMMIT" ]; then
    echo "Commit mismatch for $TAG: expected $EXPECTED_COMMIT, got $ACTUAL_COMMIT" >&2
    exit 1
fi

OUT_ABS="$(cd "$OLDPWD/$OUT_DIR" && pwd)"
go build -trimpath -ldflags="-s -w" -o "$OUT_ABS/rclone" .
"$OUT_ABS/rclone" version
