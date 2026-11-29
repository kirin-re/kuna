#!/usr/bin/env bash
# Build the self-contained fork binary: specs compiled and embedded, the
# version reported as <upstream release>-kirin.<PATCHLEVEL> (e.g. 1.1007-kirin.1).
#
#   kirin/build.sh [DEST]     DEST: copy the binary there (e.g. Kirin's runtime/kuna/kuna)
#
# Builds are large: run under a memory cap on a desktop machine, e.g.
#   systemd-run --user --scope -p MemoryMax=12G -p MemorySwapMax=0 kirin/build.sh
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
version="$("$root/kirin/version.sh")"
make specs PROFILE=release
(cd decompiler && KUNA_VERSION="$version" cargo build --release -p kuna-cli --features kuna-cli/embed-specs)
binary="$root/decompiler/target/release/kuna"
reported="$("$binary" --version)"
[ "$reported" = "kuna $version" ] || { echo "error: built binary reports '$reported', expected 'kuna $version'" >&2; exit 1; }
echo "built $binary ($reported)"
if [ $# -gt 0 ]; then
    install -m 755 "$binary" "$1"
    echo "installed to $1"
fi
