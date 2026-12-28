- **The lints read each open pull request, linked by a task or not,** in the repositories that `[gate.merge.merger]` of
  `approvals.toml` names by a row of their own. GitHub lists them, the hundred that changed last in each repository. One
  that no task links counts as one from outside, whoever opened it: it is read in the sandbox, its head is built after
  yours, and nobody is told of it. Once a task links it, it is read as before.
- **`co pr diff` prints what the lints say of a request from a fork** that your own login opened, as it does for others from
  outside.
