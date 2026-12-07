#!/usr/bin/env bash
# Checks the series: the fork's own tests, upstream's parity gates and lint, and
# optionally Kirin's engine built and tested against this checkout.
#
#   kirin/check.sh                      fork tests, parity gates, lint
#   kirin/check.sh --quick              fork tests and the parity gates only
#   kirin/check.sh --kirin PATH         also Kirin's engine tests (PATH is a Kirin checkout)
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
quick=false
kirin=""
while [ $# -gt 0 ]; do
    case "$1" in
        --quick) quick=true ;;
        --kirin) kirin="$2"; shift ;;
        *) sed -n '2,8p' "$0"; exit 2 ;;
    esac
    shift
done

step() { printf '\n=== %s\n' "$*"; }

# `make test` builds its binaries only when they are missing, so after a rebase
# it would test the previous engine: build them first.
step "build";            make binaries specs
step "fork tests"
(cd decompiler && cargo test -q -p kuna-decomp --lib kuna_srcmap)
(cd decompiler && cargo test -q -p kuna-analysis --lib kirin_macho_rust)
(cd decompiler && cargo build -q -p kirin-specs)
step "make test";        make test
step "make test-stages"; make test-stages
step "make check-spec";  make check-spec
if ! $quick; then
    step "make rust-test"; make rust-test
    step "make lint";      make lint
fi
if [ -n "$kirin" ]; then
    step "Kirin's engine against this checkout"
    "$kirin/agents/tools/engine" test --kuna "$root"
fi
echo
echo "all checks passed"
