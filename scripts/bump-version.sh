#!/usr/bin/env bash
# Sets the app version everywhere (workspace Cargo.toml, package.json,
# Cargo.lock) and adds a CHANGELOG section. Merging to main then publishes
# release vX.Y.Z (only once per version).
set -euo pipefail
v="${1:?usage: scripts/bump-version.sh X.Y.Z}"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version must look like 1.2.3" >&2; exit 1; }
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# [workspace.package] version is the first `version = ` line in the root Cargo.toml.
sed -i -E "0,/^version = \"[^\"]+\"/s//version = \"$v\"/" Cargo.toml
(cd apps/desktop && npm version "$v" --no-git-tag-version --allow-same-version > /dev/null)
cargo update --workspace --quiet

if ! grep -q "^## \[$v\]" CHANGELOG.md; then
  awk -v v="$v" -v d="$(date +%F)" '{print} /^## \[Unreleased\]/ && !done {print ""; print "## [" v "] - " d; done=1}' CHANGELOG.md > CHANGELOG.md.tmp
  mv CHANGELOG.md.tmp CHANGELOG.md
fi
echo "Version set to $v. Move the notes under '## [$v]' in CHANGELOG.md, commit, and merge to main to release."
