- **The daemon asks for a summary shortly before a conversation's cache ends:** once for each pause, in the idle chat that has
  unfinished work or an unfinished review. `summed_before = "10m"` under `[rest]` of `fresh.toml` switches it on.
  `co summary` takes a review too, `https://github.com/acme/shop/pull/7#developer`, and `co pr take` prints it. Whoever takes a
  review in a new conversation gets the whole change at the same commit too.
