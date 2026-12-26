- **What members' commands write no longer lies in the daemon's folder.** `co agent`'s jobs, the look at what a reply asks,
  the log of a command's `co publish` and the indexes of `co callers keep` go to `~/.local/state/co/members/<id>`. Your
  `[lock]` leaves that folder open. The daemon alone writes `draft-words` and `indexes`
  in its own, `~/.local/state/co/<id>`: name them in `kept` and lay the lock before you take this version. Name
  `publish.log` there once it serves, since the version before writes it from members' commands too.
  `early`, `callers` and `judge` in the daemon's folder are read no more: delete them.
