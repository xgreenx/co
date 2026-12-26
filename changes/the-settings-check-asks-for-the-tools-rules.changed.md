- **`co settings check` names each path of the lock's table without a rule of Claude Code's.** Each of `places` needs a `Read` rule in
  `.claude/settings.json`, each of `kept` an `Edit` rule or a `Read` rule. The check names the line to add as a fault, and so a
  `Write` rule with a path that has no `Edit` rule beside it. A place that stood when the lock was laid and is gone is a fault.
