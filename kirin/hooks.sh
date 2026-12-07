#!/usr/bin/env bash
# Lists every place the fork touches an upstream file, as `file:line: text`.
#
# New files (`kirin_*`, `kirin-specs`) are not listed: they cannot conflict.
# Compare the output with the patch list in kirin/README.md after a rebase.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
base="$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-*' --exclude 'kirin-*' HEAD)"
git diff --name-only --diff-filter=M "$base" HEAD -- decompiler |
    grep -v '/kirin_[^/]*$' | grep -v 'Cargo.lock$' |
    while read -r file; do
        grep -n '(kirin)' "$file" | sed "s|^|$file:|" || echo "$file: changed, but no (kirin) marker"
    done
