- **To put a member in another vendor's program under the lock,** add `[lock.own]` to `build/shell.toml`, run
  `co settings lay --lock` and then `co settings check`. An older version of `co` refuses the table, so take it out before a step
  back.
