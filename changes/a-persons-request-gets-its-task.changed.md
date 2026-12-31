- **A request that a person opens gets a review task by itself,** whether or not it asks anybody: `[theirs]` in `reviews.toml` names
  the `organisations` on GitHub and `since`, the moment from which on. The owner's own requests count, a bot's do not, and a draft
  waits until it is ready. A stranger's request makes none. Without the table nothing changes.
- **`co pr theirs` lists the open requests of people that no task reviews,** each with why, and `co pr theirs <link>` lets one in, for
  a team lead or the manager.
- **A coworker's request that merges or closes is reviewed to its end:** its seats stay open, its author still gets what was found, and
  only then its task goes on and closes. Before, a merge closed the seats that nobody had taken.
