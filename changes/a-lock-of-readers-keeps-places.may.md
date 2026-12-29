- **`kept` in `[lock.readers]` of `shell.toml` names what the commands under that lock read and never write,** as `kept` of
  `[lock]` does for the whole lock. `co lock off` goes on working from inside it: a path that holds the lock's own switch is
  refused. This holds from `co settings lay --lock` on. Before a step back to an older `co`, take `kept` out of
  `[lock.readers]` and lay the lock again: that version refuses the line, and its merges write in the daemon's folder.
- **A repair of the task store that the lock keeps from its command is refused before it writes,** with who repairs it then.
- **A merge by a command writes nothing in the daemon's folder.** The locks of the acts on GitHub, and the copies in which a
  revert is tried, stand in `~/.local/state/co/acts/<store>`, for the daemon too. Its old `acts` and `copies/reverts` are read
  no more and may go.
