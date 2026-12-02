#!/usr/bin/env bash
# Upstream's four commit gates plus CI's lint, then the fork's own tests by name
# (they are in the workspace suite too; listed so a rebase shows them first).
#
#   kirin/check.sh            everything (the workspace suite takes a while)
#   kirin/check.sh --quick    parity gates, spec check and the fork's tests only
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
quick=false
[ "${1:-}" = "--quick" ] && quick=true

step() { printf '\n=== %s\n' "$*"; }

# `make test` builds its binaries only when they are missing, so after a
# rebase it would test the previous engine: build them first.
step "build";            make binaries specs
step "fork tests"
(cd decompiler && cargo test -q -p kuna-cli --test integration kirin_)
(cd decompiler && cargo test -q -p kuna-decomp --lib kuna_srcmap)
(cd decompiler && cargo test -q -p kuna-analysis --lib kirin_macho_rust)
(cd decompiler && cargo test -q -p kuna-cli --bin kuna kirin_demangle)
step "make test";        make test
step "make test-stages"; make test-stages
step "make check-spec";  make check-spec
if ! $quick; then
    step "make rust-test"; make rust-test
    step "make lint";      make lint
fi
echo
echo "all checks passed"
