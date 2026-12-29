- **A merge that waits for a person since GitHub requires no check on its branch names the rule to set:** a ruleset with
  "Require status checks to pass", which lets it merge by itself once its checks pass. A `[[main]]` row of `runs.toml` in
  its place tells whether the branch is red, and a person still merges. With `settings_check` on, this was left out for
  every repository; now it is left out only where the settings are checked, in the company's own.
