#!/usr/bin/env bash
# Publishes branch kirin: tags HEAD kirin-<upstream tag>.<n> and pushes the branch
# and the tag to origin. Kirin's packages/kirin-engine/Cargo.toml then pins that tag.
#
#   kirin/publish.sh          shows what it would do
#   kirin/publish.sh --yes    does it
#
# The branch is force-pushed after a rebase. Tags are never moved or deleted:
# older Kirin revisions build from them.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ "$(git rev-parse --abbrev-ref HEAD)" = kirin ] || { echo "error: check out branch kirin first" >&2; exit 1; }
git diff --quiet && git diff --cached --quiet || { echo "error: the working tree has changes" >&2; exit 1; }

base="$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-*' HEAD)"
if existing="$(git tag --points-at HEAD --list "kirin-$base.*")" && [ -n "$existing" ]; then
    tag="$existing"
    echo "HEAD is already tagged $tag"
else
    last="$(git tag --list "kirin-$base.*" | sed "s/^kirin-$base\.//" | sort -n | tail -n 1)"
    tag="kirin-$base.$(( ${last:-0} + 1 ))"
    echo "would tag HEAD ($(git rev-parse --short HEAD)) as $tag"
fi
echo "would push branch kirin (force-with-lease) and tag $tag to origin"
[ "${1:-}" = --yes ] || { echo "run with --yes to do it"; exit 0; }

git rev-parse -q --verify "refs/tags/$tag" >/dev/null || git tag -a "$tag" -m "Kuna $base for Kirin"
git push --force-with-lease origin kirin
git push origin "refs/tags/$tag"
echo "published $tag. Pin it in Kirin's packages/kirin-engine/Cargo.toml."
