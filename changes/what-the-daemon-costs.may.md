- **`co` looks at what its own daemon costs:** a row of `checks.toml` with
  `daemon_cost = { mb = 250, percent = 3 }` in place of `run`. It tells once that the daemon holds over `mb` MB of
  1,048,576 bytes or uses over `percent` of one processor core, and once more when it is under that bar again. Neither
  figure has a default.
