- **Take `main`, `beside` and `short` out of `[copies.room]` in `lanes.toml` before this version serves:** it refuses the
  file while one stands there. Set `least_gb` there: without it no output ever goes for its room. No run empties its own
  build output any more. With less than 5 GB above `least_gb` free, the daemon removes the output that was used longest
  ago, that of the lanes first, then of pull requests, then of main branches, and last what `co`'s versions are built from.
- **Where `kept` of `[lock]` names each copy of a commit's run, add `copies/kept-commit`** beside the queue's folder, and
  lay the lock with `co settings lay --lock`. A line that ends with `copies/*-commit` holds it already.
