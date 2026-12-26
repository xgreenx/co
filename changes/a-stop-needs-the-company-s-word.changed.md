- **`co run stop` ends a run only where the company says so:** `stops_runs` under `[act]` in `acts/acts.toml` names the
  repositories, such as `stops_runs = ["acme/site"]`. Elsewhere the daemon refuses the stop before it asks GitHub.
  `co run again` is unchanged.
