- **The model of each claude that co starts is set in `models` under `[claude]` of `company.toml`:** `wake` for a woken
  member's session, `read`, `search` and `judge` for its helpers. Each defaults to the model co started before.
  `co settings check` refuses a model whose price co does not know.
