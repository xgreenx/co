- **A request that a person opens gets a review task by itself,** whether or not it asks anybody: `[theirs]` in `reviews.toml` names
  the `organisations` on GitHub and `since`, the moment from which on. The owner's own requests count, a bot's do not, and a draft
  waits until it is ready. A stranger's request makes none, nor does one that merged before the program heard of it. One that somebody
  holds gets its task at the next event after the hold. One that closed and was opened again is reviewed anew at its new commit.
  Without the table nothing changes.
- **`co pr theirs` lists the open requests of people that no task reviews,** each with why, and `co pr theirs <link>` lets one in, for
  a team lead or the manager.
- **A coworker's request that merges or closes is reviewed to its end:** its seats stay open, its author still gets what was found, and
  only then its task goes on and closes. Before, a merge closed the seats that nobody had taken.
