#!/usr/bin/env bash
# OpenAPI gate: lint the committed contract and prove it matches the generator.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$ROOT_DIR"

# Spectral only auto-discovers `.?spectral.*` rulesets. Point it at the
# built-in OpenAPI ruleset explicitly so the gate validates without adding a
# repository-level config file.
RULESET="$(mktemp "${TMPDIR:-/tmp}/kolo-spectral.XXXXXX.yaml")"
trap 'rm -f "$RULESET"' EXIT
printf 'extends: ["spectral:oas"]\n' > "$RULESET"

npx --yes @stoplight/spectral-cli lint --ruleset "$RULESET" openapi.json
cargo test -p kolo-server --test openapi
