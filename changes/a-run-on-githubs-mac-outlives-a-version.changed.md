- **A run on GitHub's macOS machines ends when its tests end there, also where a new version of `co` came live meanwhile.** The
  daemon alone asks GitHub and writes the end for the run that waits. Before, the waiting program asked by itself, got no token
  from a daemon of another version, and stood as running until somebody took it out.
