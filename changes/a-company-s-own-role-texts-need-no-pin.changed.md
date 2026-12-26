- **The role texts may be your company repository's own, without a pin:** leave `repo` and `commit` out of `[personality]` in
  `roles.toml`. The texts are then read from its own commits and nothing is fetched. One request may change a text and the
  prompts made from it. With both keys all is as before. `paths` may not take in `.claude/agents` then.
