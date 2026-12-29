- **`build/compiles.toml` names the features that an index is built with, and how much its build may take.** `[features]` has
  a line for each repository, such as `"<owner>/<repository>" = ["postgres", "<package>/<feature>"]`. Its commits are then
  read again, and the indexes there are serve until that is done. A feature that no package has is told beside the index.
  Under `[limits]`, `part` says how long one language's part of the code may take, `30m` without it, and `facts_mb` how much
  the facts of the crates may, 256 without it. The whole build ends after three parts. A commit that met a limit is read
  again once that is larger. Where the file does not read, what it said last holds on.
