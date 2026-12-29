- **Take `programs` out of `[leaves]` in `lanes.toml`: it is read no more.** Each command that the queue starts goes to the other
  machine, with every word as it is: names with spaces, `|`, `*` and `$` too. What the command writes into the folder stays there
  and only its text comes back, so give `--mac <reason>` where you need the files. A word that names a place on this machine, as
  `/opt/tool` or `../other`, keeps the run here.
