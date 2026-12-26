- **`co research run <name>` starts every agent of the next round at once, then a judge for each answer, and prints the
  table** within ten minutes. An agent gets its role's card as main holds it, a copy of one case's code without its history,
  and one arm's questions; the arm `today` is asked what `co` asks that role about the code. It reads its copy and nothing
  else. The answers lie by number in the research's `round-<n>`, and `drawn.json` beside them tells whose each was.
  `--arms` and `--cases` ask for a part. Answers that an earlier round left without a score get their judges first.
