- **`co pr take` prints the code around a change whole,** in place of three lines around each call: the functions that the
  changed ones call, the direct callers, and the types that the changed functions and the callers that stand whole name. `callers_whole` under `[printed]` in
  `reviews.toml` says up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, as without
  it, and so on, or `"all"`. Each one above comes by the place of its call, with the
  command of `co code` that prints it. `co pr take <link> --callers <level>` and `co pr diff <link> --into <folder>
  --callers <level>` take another level for one review. What uses a
  changed type or constant stands there by a line each, as many as an eighth of the free room takes. A constant that holds
  a function counts as a function. A review takes at most 150,000 tokens. Past that what only unchanged code names comes by
  a line each, then the callers from the farthest step on, and the text says from where on; the change itself is never cut.
  `tokens` and `tokens_per_1000_characters` under `[printed]` set the bound and how tokens are counted.
  The first line names tokens in place of characters.
- **A team lead's `co pr take` prints what the change is for, the change, what was found before and the form,** and names the
  command of `co code` for the code around it. `--callers <level>` brings that too.
