- **A run on your build server gets only the files that differ, over one connection.** The server's own `co` takes them as a pack
  of git's and starts the command: `co server run`. Each run has
  its folder, its lock and its limits. The daemon builds that `co` there for each version. The run's log says
  how long the folder and the files took. The files of submodules count as the repository's own.
