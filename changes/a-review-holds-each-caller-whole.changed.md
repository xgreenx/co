- **`co pr take` prints the code around a change whole,** in place of three lines around each call: the functions that its
  added lines call, every caller at each step up the call stack, and the types that these functions name. What uses a
  changed type or constant stands there by a line each. A review takes at most 150,000 tokens. Past that the types which
  only unchanged code names come by a line each, then the callers from the farthest step on, and the text says from where
  on; the change itself is never cut. `tokens` and `tokens_per_1000_characters` under `[printed]` in `reviews.toml` set the
  bound and how tokens are counted. The first line names tokens in place of characters.
