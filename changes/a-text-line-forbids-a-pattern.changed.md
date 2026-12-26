- **A `[[text]]` of `build/expected.toml` can forbid a pattern:** `lacks-like` holds regular expressions that no line of the
  text has, and `of = { tables-but = [files] }` asks every table of `build/` but those. So `co settings check` finds a member's
  name where the settings mean a role.
