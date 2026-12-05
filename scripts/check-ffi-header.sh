#!/usr/bin/env bash
# FFI header gate: regenerate the C header into a temp dir and fail on drift.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"

COMMITTED="docs/ffi/kolo.h"

if ! command -v cbindgen >/dev/null 2>&1; then
  echo "check-ffi-header: cbindgen is required (cargo install cbindgen --locked)" >&2
  exit 1
fi

if [ ! -f "$COMMITTED" ]; then
  echo "check-ffi-header: $COMMITTED is missing; run cbindgen --config cbindgen.toml --crate kolo-ffi --output $COMMITTED" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/kolo-ffi-header.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

cbindgen --quiet --config cbindgen.toml --crate kolo-ffi --output "$TMP_DIR/kolo.h"

if ! diff -u "$COMMITTED" "$TMP_DIR/kolo.h"; then
  echo "check-ffi-header: $COMMITTED is stale; regenerate it from cbindgen.toml" >&2
  exit 1
fi

echo "check-ffi-header: $COMMITTED matches a fresh cbindgen generate"
