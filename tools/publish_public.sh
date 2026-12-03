#!/bin/zsh
# publish_public.sh: refresh the public repository's working copy from this one (run from the repo root).
#   tools/publish_public.sh [public-checkout]   default ../release/HarbourShell-public
# The public tree is `git archive main` without the private parts below; nothing is committed or pushed here.
set -eu
PUB=${1:-../release/HarbourShell-public}
[[ -d $PUB/.git ]] || { echo "not a git checkout: $PUB" >&2; exit 2; }
PRIVATE=(memos docs/LEGAL-AUDIT.md)
# Replace every tracked file of the public tree (its .git stays), so files removed here go there too.
git -C $PUB ls-files -z | (cd $PUB && xargs -0 rm -f)
git archive main | tar -x -C $PUB
for p in $PRIVATE; do rm -rf $PUB/$p; done
find $PUB -type d -empty -not -path '*/.git/*' -delete
git -C $PUB add -A
git -C $PUB status --short | awk '{print $1}' | sort | uniq -c
