- **A run, a wake or a command past its `timeout` that `co` kills on a Mac leaves nothing running.** macOS misses a process that is
  being started while its group is killed, such as a compiler, which then lived on.
