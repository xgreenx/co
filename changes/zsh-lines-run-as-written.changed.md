- **`co hook write` changes no line for zsh any more.** A command with `$REV:crates/a.rs`, `echo ====` or
  `git grep x -- 'crates/*/src'` runs as it was written. `on` and `members` in `shell.toml` say whose containers get the
  labels of `[container]`. `~/.local/state/co/lines-repaired.jsonl` holds the lines whose containers got one.
