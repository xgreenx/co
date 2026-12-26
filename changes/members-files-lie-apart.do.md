- **Some files of members' commands moved out of the daemon's folder:** `co agent`'s jobs, the look at what a reply asks,
  the log of a command's `co publish` and the indexes of `co callers keep` go to `~/.local/state/co/members/<id>`. Your
  `[lock]` leaves that folder open. The daemon writes `draft-words` and `indexes` in its own, `~/.local/state/co/<id>`:
  name them in `kept` and lay the lock before you take this version. Name `publish.log` there once it serves. Go on naming
  single places, not the whole folder: `co tell --file` and `co msg send --file` keep their files in its `words`, and
  `co pr merge` uses its `acts` and `copies`. `early`, `callers` and `judge` there are read no more: delete them.
