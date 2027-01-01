#!/bin/sh
# Runs the one line that Claude Code hands over, under macOS's lock where the session is a locked one. The session's id
# is read from what started this script, before the line itself runs.
D='@FOLDER@'
# A command that Claude typed loads a snapshot of the session's own shell and is written for that one; a hook's line and
# a tool server's are written for `sh`.
case $1 in *"/shell-snapshots/snapshot-"*) shell=${SHELL:-/bin/sh} ;; *) shell=/bin/sh ;; esac
[ -e "$D/off" ] && exec "$shell" -c "$1"
# The shell reads the lists itself: this runs before every command, so it starts no program of its own.
# The id it found is a whole line of the list: the app's where that is one, whatever stands before it, since a
# conversation's changes with each new one.
listed() {
  id=
  [ -r "$D/$1" ] || return 1
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    case $line in
      "$CLAUDE_CODE_HOST_SESSION_ID") id=$line; break ;;
      "$CLAUDE_CODE_SESSION_ID") id=$line ;;
    esac
  done < "$D/$1"
  [ -n "$id" ]
}
# A session on more lists is held by the whole lock first, and is free before it is a reader's. Each lock has its sign:
# the whole one closes both signs, the reading one its own alone, so a member's line started in a reader's is put under
# the whole lock.
if listed sessions; then profile=$D/profile.sb sign=$D/sign
  # The variables of the whole lock alone.
@OWN_VARS@
elif listed free; then profile=
elif @READS@; then profile=$D/profile-read.sb sign=$D/sign-read
else exec "$shell" -c "$1"
fi
# The table's variables hold under either lock and for the free: they name where a program reads what is meant for it.
@VARS@
[ -n "$profile" ] || exec "$shell" -c "$1"
for need in /usr/bin/sandbox-exec "$profile" "$sign"; do
  [ -e "$need" ] || { echo "co lock: $need is missing, so nothing runs; tell your team lead, who runs \`co settings lay\`" >&2; exit 126; }
done
# Under the lock the sign is there and does not read: then this line runs under it already.
{ read -r _ < "$sign"; } 2>/dev/null || exec "$shell" -c "$1"
exec /usr/bin/sandbox-exec -f "$profile" "$shell" -c "$1"
