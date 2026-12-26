- **Take `on` and `members` out of `build/shell.toml` before the update:** `co` refuses a file that still holds them, and
  then checks no command for closed paths. `co docker` alone labels a member's container now, by `[container]`:
  `co hook write` no longer reads a command for a `docker run` without a label, nor changes a command.
