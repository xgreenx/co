- **A company names the programs that `co <name>` starts:** `[start.just]` with `start = ["just"]` and `light = ["--list"]` in
  `build/lanes.toml` makes `co just --list` start at once, and what `programs` names goes into the queue.
  - A row named `cargo`, `forge` or `playwright` takes the place of the shipped one. The keys stand in
    `crates/co-run/src/lanes/starts.toml`.
  - Give a program that takes several targets in one call, as `just` and `make` do, no target in `light`: another may stand
    behind it.
  - `[guard.<program>]` adds commands that act in the owner's name (`owners`) and options that lead out of the clone
    (`past_clone`). The shipped guards of cargo and forge hold for each row that starts one of them. `co settings check`
    names a guard whose program no row starts.
  - `co settings check` names a row that bears the name of a command of `co`, and a program without a stand-in in `bin/builds`.
- **The version before refuses a file with one of these tables:** write them once this one serves.
