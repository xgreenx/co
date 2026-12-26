- **The daemon raises its own limit of open files to 4,096 at its start:** the 256 that macOS gives it ran out in the first
  minutes after a restart, and calls of `git` and `gh` failed.
