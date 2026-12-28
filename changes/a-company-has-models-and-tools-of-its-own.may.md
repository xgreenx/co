- **A company names its own models and tools:** each list starts with what `co` had until now, and a row of the same name takes
  the place of that one.
  - `[program.<name>]` of `build/reader.toml`: a program whose help `co memory reader` reads.
  - `[unused_tools]` of `build/wake.toml`: a tool that a woken member starts without, or `false` to give one back.
  - `model` of a role in `build/roles.toml`: any model by its name.
  - `[model]` of `build/memory.toml`: the model that `co recall` finds a note by its meaning with.
  - `[program]` of `build/acts/acts.toml`: where your own programs find others, and after how many seconds one is ended.
- **The version before refuses a file with one of these keys:** write them once this one serves.
