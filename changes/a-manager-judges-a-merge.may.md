- **A manager can judge which merges need the owner:** `"<owner>/<repo>" = "manager"` in `[gate.merge.merger]`. A change
  there that no other row holds goes to the manager, not onto the owner's list: they merge it, or hand it on.
  `[gate.merge.never]` names what stays the owner's. An older version refuses the word.
- **`co pr hand-up <PR> "<why>"`** has the owner decide on one pull request, now and at each later commit; `--back` takes
  it back.
- **A `[[merge]]` line of `expected.toml` may give `"manager"` or `"owner"`:** `co settings check` then tells when a path
  that was the owner's goes to a manager.
