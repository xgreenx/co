- **`co check --since <commit>` tells what a change did to an answer.** It asks a check on both ends of the change and shows
  each place that is new, gone or answers otherwise, with both answers, and counts those that stand as before. A place on a line
  that the change left alone is compared with itself; one on a line that was written anew is told as gone and as new. The change
  starts where it left the named commit, and one without facts is built first. A line `where changed` keeps to the functions that
  the change touched. A check without a line `must` lists its places with their code: it ends with 0 where there is one and with 3
  where there is none. A crate that cargo builds twice, as one that a build script uses, counts once.
