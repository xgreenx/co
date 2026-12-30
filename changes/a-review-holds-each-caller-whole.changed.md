- **`co pr take` prints the code around a change whole,** in place of three lines around each call: the functions that the
  changed ones call, the direct callers, and the types that these functions name. `callers_whole` under `[printed]` in
  `reviews.toml` says up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, as without
  it, and so on, or `"all"`. Those above come by a line each, and the text says that the settings did it. What uses a
  changed type or constant stands there by a line each, as many as an eighth of the free room takes. A constant that holds
  a function counts as a function. A review takes at most 150,000 tokens. Past that what only unchanged code names comes by
  a line each, then the callers from the farthest step on, and the text says from where on; the change itself is never cut.
  `tokens` and `tokens_per_1000_characters` under `[printed]` set the bound and how tokens are counted.
  The first line names tokens in place of characters.
