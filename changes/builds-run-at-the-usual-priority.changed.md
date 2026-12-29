- **Every build and test on this machine runs at the usual priority:** the build of the next version, an update's own build
  and each run of the queue, the second of a lane too. On a busy machine they get their share of the cores. While the file
  `quiet` stands, a run still starts by the words of `[quiet]` in `lanes.toml`.
