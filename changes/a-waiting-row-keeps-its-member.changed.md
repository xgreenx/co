- **A row that waits for somebody else keeps its member for 15 minutes,** then the member may take another one, in an empty
  conversation. That holds for an open question, an ask, another row, a version, and a row let go for an answer with `co leave`.
  `stuck` under `[waits]` of `times.toml` says how long, counted from when the row began to wait. Once it is over, a member that
  does nothing else is told its next piece. A row that waits for its own run frees nobody, however long it takes.
