- **The page's answers say how much of each epic is done and how long its longest chain of pieces still takes.**
  `page.tasks` and the epics of `page.stream` have a `chain`: how many open pieces wait for each other, those of other
  epics among them, and the time those take by `times.toml`. It says `at_least` where nobody can tell the time of all
  that the epic waits for, and counts the pieces that never begin, as they wait for each other in a ring. The epics of
  `page.stream` have the `points` of `page.tasks` too, open and done.
