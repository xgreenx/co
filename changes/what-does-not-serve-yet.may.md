- **`co unreleased` lists what is built and does not serve yet:** what a setting switches off, what is on trial, and what
  `main` has beyond the version that runs. For the first two write `build/unreleased.toml`: for each switch what the feature
  does, why it is not on, what it needs, who turns it on, and for a trial its last day and its lead. Past that day the daemon
  asks the lead once. With the file there, `co settings check` refuses a switch that is off without an entry, and an entry
  whose switch is on.
