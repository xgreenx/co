- **`co settings check` names what the lock's table holds and Claude Code's own rules leave open.** Its tools that read and
  write files start no command, so the lock doesn't hold them. Each of `places` needs a `Read` rule in `.claude/settings.json`,
  each of `kept` an `Edit` rule or a `Read` rule. The check tells the line to add and ends as before, and names a `Write` rule with a path: Claude
  Code holds nothing by it. A place that stood when the lock was laid and is gone is a fault too.
