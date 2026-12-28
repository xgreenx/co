- **The lints read each open pull request, linked by a task or not,** in each repository of a project.
  GitHub lists them, the hundred that changed last in each, and the repositories that `projects.toml` names by a glob as
  `acme/*`. One that no task links counts as one from outside, whoever opened it: it is read in the sandbox, its head is built after
  yours, and nobody is told of it. Once a task links it, it is read as before.
- **`co pr diff` prints what the lints say of a request from a fork** that your own login opened, as it does for others from
  outside.
