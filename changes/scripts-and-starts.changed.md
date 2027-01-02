- **Small faults in how programs start and scripts are read are mended:**
  - `alone` in a repository's row of `build/server.toml` holds on this machine too: two runs here that hold one name, such as a
    port, no longer go side by side, in whichever lane they are. `co run list` names what each holds.
  - `pnpm --filter web test` and other commands behind a program's own options go into the queue as `pnpm test` does, for each
    program with `rest_as_typed`. `by_hand` reads them so too. Another spelling, such as `pnpm run test`, needs its own line in
    `programs`.
  - `past_clone` of `[guard]` is asked of a program with `rest_as_typed` too. `co pnpm --last build` is refused, since `co` is gone
    before that program ends; it dropped `--last` without a word.
  - `co settings check` tells of a `Read` rule whose path the lock can't spell, such as `Read(**/.env)`, and no longer of a name
    that the lock closes wherever it stands.
  - `co code` reads a sum such as `$((1 << 2))` within a `"$(…)"` of a script, and a `case` that begins within a word, as in
    `a=$(case`.
