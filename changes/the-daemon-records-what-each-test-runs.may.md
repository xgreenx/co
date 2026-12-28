- **The daemon records what each test runs, so a change picks fewer of them.** At a commit of main it adds the run
  `co-recorder <commit>` to the queue, in the lane of the build server: once the last record is more than 20 commits behind or
  a day old, and while nobody waits for a place. It ends that run once somebody waits, but for one a day, which goes to its
  end. A repository whose recording gave none rests for a day. A test then counts as affected where it ran a changed function there; without a record, where its code can reach one,
  and `co callers tests` says so.
- **For it `lanes.toml` names `co-recorder` among the `programs` of `[leaves]`,** and the server's image holds the program and
  `cargo-nextest`. `[record]` sets the limits: `commits = 20`, `after = "24h"`.
