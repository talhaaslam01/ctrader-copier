#!/usr/bin/env bash
# Prints the app version (the workspace version in the root Cargo.toml).
set -euo pipefail
grep -m1 -E '^version = "' "$(dirname "$0")/../Cargo.toml" | sed -E 's/^version = "(.*)"/\1/' | tr -d '\r'
