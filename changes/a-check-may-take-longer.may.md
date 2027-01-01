- **A check of your own may run longer than two minutes:** `within = "15m"` beside `run` in `build/checks.toml` is how long its
  program has to end, less than its `every`. It starts once what the others found is told, and they wait until it ended. After
  a failure its address hears at once, and it is tried again at its next `every`. A version before this one refuses the key.
