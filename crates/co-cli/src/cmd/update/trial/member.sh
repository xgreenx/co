# A member's headless session: it records this process as Claude Code records a running claude, then becomes the program
# named claude that the daemon looks for among a caller's processes. The exec keeps the pid and the start time that the
# record names.
started=$(LC_ALL=C ps -o lstart= -p $$ | sed 's/ *$//')
printf '{"pid":%d,"procStart":"%s"}\n' $$ "$started" > "$HOME/.claude/sessions/$$.json"
exec "$@"
