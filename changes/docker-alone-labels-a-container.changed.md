- **`co docker` alone labels a member's container.** `co hook write` no longer reads a command for a `docker run` without a
  label, nor changes a command. `on` and `members` leave `shell.toml`, and `co` refuses a file that still holds them.
