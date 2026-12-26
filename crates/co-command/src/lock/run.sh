#!/bin/sh
# Runs the one line that Claude Code hands over, under macOS's lock where the session is a locked one. The session's id
# is read from what started this script, before the line itself runs.
D='@FOLDER@'
# A command that Claude typed loads a snapshot of the session's own shell and is written for that one; a hook's line and
# a tool server's are written for `sh`.
case $1 in *"/shell-snapshots/snapshot-"*) shell=${SHELL:-/bin/sh} ;; *) shell=/bin/sh ;; esac
[ -e "$D/off" ] && exec "$shell" -c "$1"
# The shell reads both files itself: this runs before every command, so it starts no program of its own.
locked=
[ -r "$D/sessions" ] && while IFS= read -r id; do
  case $id in "$CLAUDE_CODE_HOST_SESSION_ID" | "$CLAUDE_CODE_SESSION_ID") [ -n "$id" ] && locked=1 ;; esac
done < "$D/sessions"
[ -n "$locked" ] || exec "$shell" -c "$1"
@VARS@
for need in /usr/bin/sandbox-exec "$D/profile.sb" "$D/sign"; do
  [ -e "$need" ] || { echo "co lock: $need is missing, so nothing runs; tell your team lead, who runs \`co settings lay\`" >&2; exit 126; }
done
# Under the lock the sign is there and does not read: then this line runs under it already.
{ read -r sign < "$D/sign"; } 2>/dev/null || exec "$shell" -c "$1"
exec /usr/bin/sandbox-exec -f "$D/profile.sb" "$shell" -c "$1"
