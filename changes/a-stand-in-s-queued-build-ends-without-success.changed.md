- **`co cargo`, `co forge` and `co playwright` take `--stand-in`,** for a stand-in of the program on PATH that hands its
  words over: a run put into the queue then ends with exit code 75 and says that no result is there yet, so that
  `cargo test && git push` stops; a light command keeps the program's own code.
