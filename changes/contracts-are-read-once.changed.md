- **The lints read the contracts of every open request,** beside the call paths and from the same run of solc, and need no
  clone of a member. New for Solidity: code that nobody uses, one value under two names, a body that stands twice under
  other names, flags that stand for one state, a loop in a loop over the same list, and a loop over a list that anybody
  makes longer. `[solc]` in `lints.toml` has no reader any more and may go.
