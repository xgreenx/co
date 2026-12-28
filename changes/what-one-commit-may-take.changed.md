- **What a commit may take has a limit everywhere it is read:** 16 MB of paths, 16 MB of names of its libraries, 2 GB of
  files on the disk and 64 MB of changed lines. A commit past one of the first three gets no index, and the daemon's log
  says which limit it was.
