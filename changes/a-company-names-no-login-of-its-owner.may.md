- `login` under `[owner]` of `company.toml` may be left out in a company whose owner has no account at GitHub. No comment,
  review or merge on GitHub then counts as the owner's, the board searches nothing by their login, an act on their account
  is refused with the setting that is missing, and `co settings check` says so in a line.
