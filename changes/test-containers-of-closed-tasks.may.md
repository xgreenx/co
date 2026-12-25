- **`co` removes what tests of closed tasks left in Docker:** a row of `checks.toml` with
  `docker_tests = { closed_for = "24h", removes = true }` in place of `run`. A stopped container whose label names such a
  task goes, by its id, and is told. One that runs, one with the label `keep`, one whose label came with its image, one of
  an open or unknown task, and every volume stay. `removes = false` only says what would go. The labels are those of
  `[container]` in `shell.toml`.
