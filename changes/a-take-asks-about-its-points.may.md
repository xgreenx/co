- **The points in work are an aim:** `co take` refuses no row for its points any more. It asks, all at once and with the
  command that answers, why a member takes several rows past the `allowance` of `routing.toml` (`--because "<why>"`),
  why it stays under it while other free rows of the task fit (`--alone "<why>"`, which gives the named rows alone, or one more with `--with <row>`), and
  with `asks_split = true` why nobody else can do a part of a row of more than three points (`--whole "<why>"`). The answers are kept with the take.
- **`co take <task> <row> --with <row>`** takes several rows at once. One that is gone meanwhile is left out, and an offer
  of several rows names them all in its command.
