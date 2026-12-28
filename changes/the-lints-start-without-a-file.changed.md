- **The lints run in a company that has no `lints.toml`:** each does what it starts with, and the author of a change is
  asked about its finds. Before, `free-function` alone ran there, and refused.
- **No lint refuses until the settings say so.** `free-function` starts as `told`, like the others. To keep it as it was,
  write `mode = "refuse"` under `[lint.free-function]`.
- **`asked = false` in `lints.toml` means that no lint runs.** Before, `free-function` still refused there.
