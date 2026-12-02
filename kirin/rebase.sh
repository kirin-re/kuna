#!/usr/bin/env bash
# Move the fork's patch series onto a newer upstream release.
#
#   kirin/rebase.sh v1.1012     onto that release tag
#   kirin/rebase.sh latest      onto the newest upstream release
#   kirin/rebase.sh --finish    after resolving conflicts and `git rebase --continue`
#
# The old series is kept as branch kirin-on-<old tag>, so a bad rebase is undone
# with `git reset --hard kirin-on-<old tag>`. rerere is enabled for this clone,
# so a conflict resolved once is replayed on the next rebase.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
git config rerere.enabled true
git config rerere.autoupdate true

base() { git describe --tags --abbrev=0 --match 'v[0-9]*.[0-9]*' --exclude '*-*' "${1:-HEAD}"; }

finish() {
    local new old
    new="$(base)"
    old="$(git config kirin.rebase-from || true)"
    echo "series now on $new"
    # The release workflow reads the version from this tag.
    git push --quiet origin "refs/tags/$new" || echo "warning: could not push $new to origin" >&2
    if [ -n "$old" ] && git rev-parse -q --verify "kirin-on-$old" >/dev/null; then
        echo
        echo "=== how each patch changed (git range-diff):"
        git --no-pager range-diff "$old..kirin-on-$old" "$new..HEAD" || true
    fi
    echo
    "$root/kirin/check.sh" --quick
    echo
    echo "Next: kirin/check.sh (full suite), then kirin/build.sh, then run Kirin's live tests"
    echo "against the new binary (see kirin/README.md)."
    git config --unset kirin.rebase-from || true
}

case "${1:-}" in
    --finish) finish; exit 0 ;;
    '') sed -n '2,10p' "$0"; exit 2 ;;
esac

# The series' branch (kirin-server; kirin holds the older grammar patch).
branch="$(git rev-parse --abbrev-ref HEAD)"
case "$branch" in kirin|kirin-server) ;; *) echo "error: check out the series' branch (kirin-server) first" >&2; exit 1 ;; esac
git diff --quiet && git diff --cached --quiet || { echo "error: the working tree has changes" >&2; exit 1; }

git fetch --quiet --tags upstream
new="$1"
if [ "$new" = latest ]; then
    new="$(git tag --list 'v[0-9]*.[0-9]*' --sort=-v:refname | awk '!/-/' | head -n 1)"
fi
git rev-parse -q --verify "refs/tags/$new" >/dev/null || { echo "error: no tag $new" >&2; exit 1; }
old="$(base)"
[ "$old" != "$new" ] || { echo "already on $new"; exit 0; }

git branch -f "kirin-on-$old" HEAD
git config kirin.rebase-from "$old"
echo "rebasing $(git rev-list --count "$old..HEAD") fork commits from $old onto $new"
echo "(old series kept as kirin-on-$old)"
if git rebase --onto "$new" "$old" "$branch"; then
    finish
else
    cat >&2 <<EOF

Conflicts. kirin/README.md lists every place the fork touches upstream code
and what each hook is for. Resolve, \`git add\`, \`git rebase --continue\`,
then run: kirin/rebase.sh --finish
To abandon: git rebase --abort
EOF
    exit 1
fi
