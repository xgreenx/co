#!/bin/sh
# Laid by co.
# git's pre-push hook for the checkout of this repository, its worktrees and the task store: nothing is sent to an
# address besides `repository` in `build/company.toml`. git gives the address it will use, after every remote, rule and
# setting. `.git/hooks/pre-push` runs it for any git, and `bin/shims/git` names this folder at each push of a session.
repository=$(sed -n 's/^repository = "\([^"]*\)".*/\1/p' "$(dirname "$0")/../../company.toml" | head -n 1)
[ -n "$repository" ] || {
  echo "co: build/company.toml names no \`repository\`, so no address can be checked. Nothing was sent." >&2
  exit 1
}
to=$(printf %s "$2" | tr '[:upper:]' '[:lower:]')
ours=https://github.com/$(printf %s "$repository" | tr '[:upper:]' '[:lower:]')
case "$to" in "$ours" | "$ours/" | "$ours.git" | "$ours.git/") exit 0 ;; esac
echo "co: from this checkout a push goes to https://github.com/$repository alone, and this one would go elsewhere: \`git remote get-url --push --all origin\` prints where, and \`git config --show-origin --get-regexp '^(remote|url)\\.'\` which setting says so. Tell your team lead. Nothing was sent." >&2
exit 1
