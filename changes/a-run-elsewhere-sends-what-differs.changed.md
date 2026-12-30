- **A run on your build server gets only the files that differ, over one connection.** The server's own `co` takes them as a pack
  of git's and starts the command: `co server run`. It has the folders, locks and limits of `server/run.sh`. A server that has
  no `co` of this version yet runs the scripts as before; the lints' order `co-lints program` builds it there. The run's log says
  how long the folder and the files took. A repository with submodules still sends all of its
  files after each change.
