- **Take `main`, `beside` and `short` out of `[copies.room]` in `lanes.toml` before this version serves:** it refuses the
  file while one stands there. No run empties its own build output any more, and none goes for want of room, nor does what
  `co`'s versions are built from. Set `least_gb` there: with fewer GB free no run starts, and it says so.
- **Where `kept` of `[lock]` names each copy of a commit's run, add `copies/kept-commit`** beside the queue's folder, and
  lay the lock with `co settings lay --lock`. A line that ends with `copies/*-commit` holds it already.
