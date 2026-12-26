- **`co research run <name>` starts every agent of a round at once,** each with its role's card as main holds it, a copy of
  one case's code without its history, and one arm's questions. The arm `today` is asked what `co` asks that role about the
  code. An agent reads its copy and nothing else, and has eight minutes and its share of `round_dollars`. The answers lie by
  number in the research's `round-<n>/answers`, and `drawn.json` beside them tells whose each was.
