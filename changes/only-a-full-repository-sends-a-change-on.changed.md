- **A change goes into an open request only where the repository has as many as it may:** shared files alone refuse no request any
  more. They choose which one the change goes into: the one that shares the most files with it, among the ready ones as among the
  drafts. A repository keeps the old rule with `same_files = true` in its `[[main]]` row of `runs.toml`: there one goes into an open
  request that changes the same files or serves the same feature.
