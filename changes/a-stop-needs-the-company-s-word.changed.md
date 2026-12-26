- **`co run stop` ends a run only where the company says so:** `stops` in `runs.toml` names the repositories, such as
  `stops = ["acme/site"]`. Elsewhere the daemon refuses the stop before it asks GitHub. `co run again` is unchanged.
