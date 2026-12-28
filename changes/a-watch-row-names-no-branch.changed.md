- **A `[[main]]` row of `runs.toml` names no branch any more.** It stands for the repository's default branch, which GitHub
  tells: the watch of its checks, the stop of merges on a red one, and the checks that a request must pass all go by that.
  A row that still says `branch = "..."` is read, and the line decides nothing: take it out.
