- **`kept` in `[lock.readers]` of `shell.toml` names what the commands under that lock read and never write,** as `kept` of
  `[lock]` does for the whole lock. It stops a mistake, and nobody who means it: `co lock off` goes on working from inside,
  and a path that holds the lock's own switch is refused. This holds from `co settings lay --lock` on. Before a step back to
  an older `co`, take `kept` out of `[lock.readers]` and lay the lock again: that version refuses the line, and its merges
  write in the daemon's folder.
- **A repair of the task store that the lock keeps from its command is refused before it writes,** with who repairs it then.
- **A merge by a command writes nothing in the daemon's folder.** The locks of the acts on GitHub move to
  `~/.local/state/co/acts/<store>/locks` at the first act, and a link stands in their old place, so an older `co` that still
  runs takes the same ones. A command tries a revert in copies of its own beside them, the daemon in its own as before.
- **git takes no replaced commit in a copy:** what stands in `refs/replace` changes no merge that `co` tries.
- **A link at the place of a lock file is refused,** and the file that it names is neither made nor locked.
