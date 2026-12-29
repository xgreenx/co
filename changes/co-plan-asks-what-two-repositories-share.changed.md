- **`co plan` asks what a new row shares with a row of another repository.** Where an open row serves the same feature and has no
  repository in common with the new one, the write is refused until the new row's cell `shares` names it, `T-0002/Marks: the marks
  of the page`, or says `none`. Whoever writes, reviews or merges one side is asked for the other. `co plan row --set shares=…` adds
  the column to a table without it.
