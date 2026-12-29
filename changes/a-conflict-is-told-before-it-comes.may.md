- **The author of a request hears that it conflicts with a ready one before that one merges:** `conflicts_ahead = true` in
  the `[[main]]` row of `runs.toml` switches it on for a repository. The notice names the ready request, its author and the
  files, once for each pair, and wakes nobody. Without the line nobody hears of it. The version before refuses the key.
