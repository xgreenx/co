- **The daemon says whether one more request opens,** from a list it keeps of each repository's open ones: it asks GitHub
  again only once an event of that repository came, and for a draft that is to be ready. Without a daemon that answers,
  `gh` runs, and standard error says so.
- **The nearest request is one where a join holds up least:** first one that nobody reads and that has under 500 changed
  lines, then a larger one that nobody reads, then the one with the fewest verdicts. Only where each says why it stands
  alone does the refusal say to wait.
- **`co pr join` takes a request of any size,** and refuses `--row` where the branch has a request, whose rows go along.
- **`co pr join` from a branch without a request** is for your open row there, or for those `--row` names. The author's
  later `co pr link --row` keeps the rows that others joined.
