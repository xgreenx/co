- **The application in Slack answers from the version that users have.** A source of `slack.toml` names their site,
  `at = { live = { site = "https://example.com" } }`, and is read at the commit that the site's scripts name, whichever
  way it went live. Where they name none of the main branch, or several, the source stays out. A private repository is
  read where its source says `private = true`, signed in as the App. The answerer hears each repository's version, and
  which it can't read now.
- **A source of `slack.toml` can open several parts of its repository,** each to its own askers:
  `open = [{ paths = ["docs"], level = "company" }, { paths = ["."], level = "work" }]`. A source with `paths` and `level`
  on its own row reads as before.
