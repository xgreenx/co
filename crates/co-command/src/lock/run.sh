#!/bin/sh
# Runs the one line that Claude Code hands over, under macOS's lock where the session is a locked one. The session's id
# is read from what started this script, before the line itself runs.
D='@FOLDER@'
[ -e "$D/off" ] && exec /bin/sh -c "$1"
locked=
for id in "$CLAUDE_CODE_HOST_SESSION_ID" "$CLAUDE_CODE_SESSION_ID"; do
  [ -n "$id" ] && /usr/bin/grep -qxF -- "$id" "$D/sessions" 2>/dev/null && locked=1
done
[ -n "$locked" ] || exec /bin/sh -c "$1"
for need in /usr/bin/sandbox-exec "$D/profile.sb" "$D/sign"; do
  [ -e "$need" ] || { echo "co lock: $need is missing, so nothing runs; tell your team lead, who runs \`co settings lay\`" >&2; exit 126; }
done
# Under the lock the sign is there and does not read: then this line runs under it already.
/bin/cat "$D/sign" >/dev/null 2>&1 || exec /bin/sh -c "$1"
exec /usr/bin/sandbox-exec -f "$D/profile.sb" /bin/sh -c "$1"
