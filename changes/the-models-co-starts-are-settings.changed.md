- **The model of each claude that co starts is set in `models` under `[claude]` of `company.toml`:** `wake` for a woken
  member's session, `read`, `search` and `judge` for its helpers. Each defaults to the model co started before.
  `co agent --model` takes `read` or `search`; `sonnet` and `haiku` still mean them.
  `co settings check` tells of a model whose price co does not know. The version before refuses the key `models`: write it
  after the update, and take it out before a way back.
