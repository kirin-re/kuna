#!/usr/bin/env bash
# Print the fork's version: the upstream release it is based on, then
# -kirin.<PATCHLEVEL>. The base is the nearest upstream release tag (vMAJOR.MINOR)
# behind HEAD, so it follows a rebase without editing anything.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
base="$(git describe --tags --abbrev=0 --match 'v[0-9]*.[0-9]*' --exclude '*-*' HEAD)"
level="$(tr -d '[:space:]' < kirin/PATCHLEVEL)"
echo "${base#v}-kirin.${level}"
