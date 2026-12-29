- **`co hook write` reads no command any more:** the system's lock closes files to a member's commands, by `[lock]` in
  `build/shell.toml`, and the stand-ins of `cargo`, `forge` and `playwright` queue builds. With the links of
  `pnpm` and `npx` beside them, `pnpm test` queues too. Every other command, such as `npm test`, gets into the queue by
  `co run add` alone. Before the update, lay the lock
  for all who shall not read a closed file, and take `closed`, `refuse_crashed` and `[instead]` out of `build/shell.toml`:
  `co` refuses a file that still holds them. Go through the `Read` rules of `permissions.deny` too: from now on they hold
  Claude's own tools alone, so name in `places` of `[lock]` each path that no command shall read. And put
  `mcp__terminal__run_in_terminal` into `permissions.deny`: the app's terminal runs a line outside the lock. After the update,
  take the entries of `closed` and `refuse_crashed` out of `build/unreleased.toml`.
- **`co hook write` starts before Claude's file tools alone,** so a command waits for it no more. With the update, put
  `Write|Edit|MultiEdit` in the place of the `matcher` of that hook in `.claude/settings.json`: `co settings check` asks for it.
- **`co settings check` tells of each `Read` rule of `permissions.deny` whose path no place of the lock covers.** Commands
  read such a path. It is no fault: a program that a command starts may need it.
- **`[[closed]]` in `build/expected.toml` is asked by nobody.** It may stay until the update, and goes after it.
- **The hourly walk for closed places at any depth goes by the lock's `places`,** not by `.claude/settings.json`.
- **The hook refuses Claude's file tools alone in its own memory folders:** a command that writes there runs, unless the
  lock keeps the folder.
