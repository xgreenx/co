- **The hook that keeps builds in the queue takes a program's short names from the table that starts it:** `aliases` of its row,
  the company's rows in `build/lanes.toml` included. A new key `spelled` names other words that start it, as
  `["pnpm", "exec", "playwright"]`. A row of the company named `cargo` or `forge` takes the place of the whole shipped one, so
  it names its `aliases` too.
