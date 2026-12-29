# Puts the `main` that came with the order into the checkout it runs in, as `dev`. $1: a line with the commit, then git's pack of
# that one commit. The branch `main` and `origin/main` stand on it; git writes the files that differ and leaves all others their
# times.
set -euo pipefail
{ read -r commit; git unpack-objects -q; } < "$1"
# The commits before it did not come along.
echo "$commit" >> .git/shallow
git update-ref refs/remotes/origin/main "$commit"
git checkout -q -B main "$commit"
