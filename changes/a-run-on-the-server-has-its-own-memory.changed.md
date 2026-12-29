- **A run on the build server that takes too much memory ends alone.** Each run gets 40 % of the machine's memory; before,
  all runs shared one limit, and one could end another. The user of the runs needs a systemd manager of its own:
  `server/README.md` says how. Without it each run is refused, with the reason.
