- **A main branch that a schedule or a merge queue tests stands as those runs say.** Only the runs of pushes counted, so
  such a branch counted as unknown.
- **`most_joined` and `most_lines` are new keys of `[[main]]` in `runs.toml`:** how many changes that serve no feature in
  common go into one request, and how many lines a change without points has at most to go in with others. Without them it
  stays at 3 and 1500.
