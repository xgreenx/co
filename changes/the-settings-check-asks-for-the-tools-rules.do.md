- **Give each path of `[lock]` in `build/shell.toml` its rule in `permissions.deny` of `.claude/settings.json`:** one of `places`
  needs a `Read` rule, one of `kept` an `Edit` rule or a `Read` rule, and a `Write` rule needs an `Edit` rule for the same path
  beside it. `co settings check` of this version calls a path without its rule a fault and names the line to add, so a trial that
  runs the check stops there. A place that stood when the lock was laid and is gone is a fault too.
