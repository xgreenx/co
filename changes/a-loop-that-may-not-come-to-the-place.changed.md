- **`co check` says `in a loop` only of a loop that comes to the place on each round.** One that reaches it behind a branch, such
  as a `match` in the function that it calls, counted whatever the values were, so `must not in a loop` gave a wrong no. Now the
  answer is "can't tell" and names the branch. A failure on the way counts as one where the loop goes on after it, and not where
  it ends the loop. A loop around the place itself counts as before.
