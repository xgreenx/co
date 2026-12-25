- **`wait = "5m"` in `[gate.merge.self]` of `approvals.toml`:** a complete line merges by itself no sooner than that after it
  was sent and after the last verdict on its request, so that a member can still hold it with `co pr hold`. Without it such
  a line merges at once.
