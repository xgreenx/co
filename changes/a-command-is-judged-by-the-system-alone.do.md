- **`co hook write` reads no command any more:** the system's lock closes files to a member's commands, by `[lock]` in
  `build/shell.toml`, and the stand-ins of `cargo`, `forge` and `playwright` queue builds. Before the update, lay the lock
  for all who shall not read a closed file, and take `closed`, `refuse_crashed` and `[instead]` out of `build/shell.toml`:
  `co` refuses a file that still holds them. Go through the `Read` rules of `permissions.deny` too: from now on they hold
  Claude's own tools alone, so name in `places` of `[lock]` each path that no command shall read. And put
  `mcp__terminal__run_in_terminal` into `permissions.deny`: the app's terminal runs a line outside the lock. After the update,
  take the entries of `closed` and `refuse_crashed` out of `build/unreleased.toml`.
- **`[[closed]]` in `build/expected.toml` is asked by nobody.** It may stay until the update, and goes after it.
- **The hourly walk for closed places at any depth goes by the lock's `places`,** not by `.claude/settings.json`.
- **The hook refuses Claude's file tools alone in its own memory folders:** a command that writes there runs, unless the
  lock keeps the folder.
