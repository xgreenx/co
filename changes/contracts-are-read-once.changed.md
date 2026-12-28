- **The lints read the contracts of every open request,** beside the call paths and from the same run of solc, and need no
  clone of a member. New for Solidity: code that nobody uses, one value under two names, a body that stands twice under
  other names, flags that stand for one state, a loop in a loop over the same list, a loop over a list that anybody makes
  longer, and branches on one value that several functions repeat (`repeated-branches`). A mode that `lints.toml` sets for
  one of these lints holds for contracts from this version on. `[solc]` there has no reader any more and may go.
