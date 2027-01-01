- **A check of your own may run longer than two minutes:** `within = "15m"` beside `run` in `build/checks.toml` is how long its
  program has to end. The checks run one after another, so the others wait for it. A version before this one refuses the key.
