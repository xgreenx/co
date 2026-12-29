- **The folders of programs are a setting:** `program_folders` at the top of `shell.toml` names them, below the home, the
  first one first; without the line they are `~/.cargo/bin` and `~/.foundry/bin`. The builds that `co` starts, `co cargo`,
  a session's PATH, the hook after a merge and a run of `co run add --commit` all look there. Write the line once this
  version serves: the one before refuses settings with it. Then lay the hook anew with `co settings lay --hooks`.
- **A run of a commit says which of them it leaves out, and why:** one that is not there, or that the lock does not keep
  whole. A link through `..` to a kept place counts as kept. `co settings check` names a folder that is gone,
  and calls it a fault where `kept` of `[lock]` does not hold a folder that `program_folders` names.
