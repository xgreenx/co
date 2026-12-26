- **The daemon says whether one more request opens,** from a list it keeps of each repository's open ones: it asks GitHub
  again only once an event of that repository came, and for a draft that is to be ready. Without a daemon that answers,
  `gh` runs, and standard error says so.
- **The nearest request leaves out those that a join would hold up:** one that somebody reads or gave a verdict on, and one
  of 500 changed lines or more. Where none is left, the refusal says to wait until one merged.
- **`co pr join` from a branch without a request** is for your open row there, or for those `--row` names. The author's
  later `co pr link --row` keeps the rows that others joined.
